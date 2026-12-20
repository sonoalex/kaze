# kaze-messenger: message bus and workers

Status: proposed · 2026-12-20

## Intent

Give Kaze apps what Symfony Messenger gives PHP apps: dispatch a message (an event such as
`UserCreated`, or a command/job such as `SendWelcomeEmail`) from an HTTP handler, and have it
handled either right away or later by a worker, with retries and a place where failed messages
end up.

The point is to move slow or failure-prone work (emails, webhooks, third-party APIs, reports)
out of the request, and to let modules react to each other's events without calling each other
directly, which fits the hexagonal structure of `users-api`.

It ships as a separate crate so `kaze-web` can be published without waiting for it.

## Goals

- A `MessageBus` that dispatches typed messages; handlers registered per message type.
- Routing per message type: unrouted messages are handled synchronously inside `dispatch`;
  routed messages are serialized and sent to a named transport.
- Workers that consume one or more transports, with configurable concurrency and graceful
  shutdown, runnable in the same process as the HTTP server or in a separate binary.
- Retries with exponential backoff per transport, then a failure transport (dead letter) whose
  messages can be listed, retried or removed.
- Startup validation in the Kaze style: misconfiguration panics at build time with a message
  that starts with `Kaze messenger:` and says how to fix it.
- First-class testing: assert what was dispatched, and process queued messages
  deterministically in a test.
- Phase 2: a durable PostgreSQL transport with a transactional outbox.

## Non-goals (for now)

- Redis, RabbitMQ, SQS or other transports.
- Several buses (command / query / event buses). One bus is enough at this size.
- Scheduled / cron messages.
- Bus middleware (Symfony's middleware stack). Tracing spans are built in instead.
- Exactly-once delivery. Delivery is at least once (see below).

## Anti-goals

- `kaze-web` must not depend on `kaze-messenger`, and `kaze-messenger` must not depend on any
  database. The PostgreSQL transport lives in its own crate, the same way `kaze-testdb` does.
- No string-typed handler lookup at call sites: users dispatch Rust values, never names.
- No silent message loss on a durable transport: a message is removed only after it was handled
  or moved to the failure transport.

## Constraints

- MSRV Rust 1.85, edition 2021, workspace versions in the root `Cargo.toml`.
- Logging through `tracing`, never `println!`. `#![warn(missing_docs)]`, zero clippy warnings.
- Existing workspace dependencies preferred: `async-trait`, `serde`, `serde_json`, `tokio`,
  `futures-util`, `uuid`, `tracing`. `sqlx` only in the phase 2 crate.

## Approaches considered

| | Approach | Trade-off |
|---|---|---|
| A | In-process only (tokio channels, no serialization) | Simplest, but messages vanish on a crash or deploy, so it cannot carry real jobs. |
| **B** | **Own crate with pluggable transports: in-memory first, PostgreSQL in phase 2** | **More to build, but matches Symfony Messenger's model and Kaze's style (typed API, startup validation, test helpers), and the PostgreSQL outbox fits `users-api`.** |
| C | Wrap [apalis](https://crates.io/crates/apalis) | Less to build and it already has PostgreSQL/Redis backends, but its job-centric API looks nothing like Messenger or Kaze, and startup validation would be bolted on. |

**Picked: B** (by the user, 2026-12-20).

## Design

### Crates

- `crates/kaze-messenger`: bus, routing, envelope, retry, worker, `InMemoryTransport`, test
  helpers. No dependency on `kaze-web` (integration is just `app.provide(bus)`), no database.
- `crates/kaze-messenger-postgres` (phase 2): `PgTransport` and the outbox, depends on `sqlx`.

### Messages

```rust
#[derive(Serialize, Deserialize)]
pub struct UserCreated { pub id: i64, pub name: String }

impl Message for UserCreated {
    const NAME: &'static str = "users.user_created";
}
```

- `Message: Serialize + DeserializeOwned + Send + Sync + 'static` with a stable `NAME`, so
  renaming the Rust type does not break messages already queued.
- Two message types with the same `NAME` panic at build time.

### Handlers

```rust
#[async_trait]
pub trait Handler<M: Message>: Send + Sync + 'static {
    /// Stable name, unique among the handlers of `M`. Defaults to the type name.
    fn name(&self) -> &'static str { std::any::type_name::<Self>() }
    async fn handle(&self, message: M) -> Result<(), BoxError>;
}
```

- Handlers are structs that receive their dependencies in their constructor (the Rust version
  of Symfony's handler services), or closures registered with an explicit name:
  `messenger.handle("send_welcome_email", |msg: UserCreated| async move { ... })`.
  Closures need an explicit name because two closures in the same function share a type name.
- A message may have several handlers (an event). Duplicate handler names for one message panic.
- Returning `Err(UnrecoverableError::new(e))` skips the remaining retries and sends the message
  straight to the failure transport.
- A panic in a handler is caught (`catch_unwind`) and treated as a failed attempt.

### Building

```rust
let mut messenger = Messenger::new();
messenger
    .transport("async", InMemoryTransport::new())
    .transport("failed", InMemoryTransport::new())
    .failure_transport("failed")
    .retry("async", RetryStrategy::exponential(3, Duration::from_secs(1), 2.0))
    .route::<UserCreated>("async")
    .handler::<UserCreated, _>(SendWelcomeEmail::new(mailer))
    .handle("audit_user_created", |msg: UserCreated| async move { Ok(()) });

let messenger = messenger.build(); // validates; panics on misconfiguration
let bus: MessageBus = messenger.bus(); // cheap Clone (Arc inside)
app.provide(bus.clone()); // HTTP handlers take Inject<MessageBus>
```

`build()` panics (`Kaze messenger: ...`) when:
- a message is routed to a transport that was not registered;
- a routed message has no handler;
- the failure transport or a `retry` target is not a registered transport;
- two message types share a `NAME`, or two handlers of a message share a name.

### Dispatching

- `bus.dispatch(msg).await -> Result<(), DispatchError>`.
- `bus.dispatch_with(msg, DispatchOptions::new().delay(d)).await` for a delayed message.
- **Unrouted message:** every handler runs in registration order inside `dispatch`. All handlers
  run even if one fails; the errors are returned together in `DispatchError::Handlers`.
  An unrouted message with no handler returns `DispatchError::NoHandler` (dispatching an event
  nobody listens to yet is a bug worth seeing, as in Symfony).
- A delay on an unrouted message returns `DispatchError::DelayRequiresTransport` instead of
  sleeping inside the request (assistant's call).
- **Routed message:** serialized to JSON into an `Envelope` and sent to the transport.
  `dispatch` returns once the transport accepted it.

### Envelope

```rust
pub struct Envelope {
    pub id: Uuid,                     // v4
    pub name: String,                 // Message::NAME
    pub body: serde_json::Value,
    pub attempts: u32,
    pub available_at: SystemTime,     // delays and retry backoff
    pub handled_by: Vec<String>,      // handlers that already succeeded
    pub last_error: Option<String>,
    pub headers: BTreeMap<String, String>,
}
```

`handled_by` makes retries skip handlers that already succeeded, so a failing audit handler does
not send the welcome email twice.

### Transports

```rust
#[async_trait]
pub trait Transport: Send + Sync + 'static {
    async fn send(&self, envelope: Envelope) -> Result<(), BoxError>;
    /// Waits up to `timeout` for a message that is available now.
    async fn receive(&self, timeout: Duration) -> Result<Option<Envelope>, BoxError>;
    /// The message was handled (or moved elsewhere): remove it.
    async fn ack(&self, envelope: &Envelope) -> Result<(), BoxError>;
    /// Put it back to be delivered again at `envelope.available_at`.
    async fn retry(&self, envelope: Envelope) -> Result<(), BoxError>;
    /// For the failure transport: inspect and remove stored messages.
    async fn list(&self, limit: usize) -> Result<Vec<Envelope>, BoxError>;
    async fn remove(&self, id: Uuid) -> Result<bool, BoxError>;
}
```

`list` and `remove` have default implementations that return a "not supported" error, so a
transport that is never used as a failure transport does not need them (assistant's call).

`InMemoryTransport` keeps messages ordered by `available_at`, wakes receivers with
`tokio::sync::Notify`, and is **not durable**: messages are lost when the process exits. It is
meant for development, tests and work that may be lost.

### Retries and failures

- `RetryStrategy::exponential(max_retries, delay, multiplier)` with an optional `max_delay`;
  `RetryStrategy::none()`. Default per transport: 3 retries, 1 s, ×2 (Symfony's defaults).
- On failure the worker increments `attempts`, records `last_error`, sets `available_at` from the
  strategy and calls `transport.retry`. When retries are exhausted (or the error is
  unrecoverable) it sends the envelope to the failure transport and acks it on the original one.
  Without a failure transport the message is dropped and logged with `tracing::error!`.
- A message whose `NAME` has no registered handler (e.g. sent by a newer version of the app) is
  treated as unrecoverable.
- `messenger.failed()` returns a handle over the failure transport: `list(limit)`,
  `retry(id)` (resets `attempts`, sends it back to its original transport, recorded in the
  `x-original-transport` header) and `remove(id)`.

### Workers

```rust
let worker = messenger.worker(["async_high", "async"]).concurrency(4);
worker.run().await;                       // until Ctrl+C / SIGTERM
worker.run_with_shutdown(signal).await;   // until `signal` completes
```

- Transports are polled in the given order, so the first one has priority.
- Up to `concurrency` messages are handled at once (default 1).
- One `tracing` span per message (id, name, transport, attempt).
- On shutdown the worker stops receiving and waits up to 30 s for in-flight messages, like
  `App::serve`. Messages still in flight after that are not acked: a durable transport
  redelivers them, the in-memory one loses them.
- `messenger.worker([...])` panics if a name is not a registered transport.
- Running next to the server: share one shutdown signal (e.g. a `tokio::sync::watch` channel)
  between `app.serve_with_shutdown` and `worker.run_with_shutdown`, and `tokio::join!` them.
  The README documents this pattern; a separate worker binary is equally supported.

### Delivery guarantees

At least once. A message can be handled twice (crash after the handler ran but before the ack,
or a retry after a partial failure), so handlers must be idempotent. This is documented
prominently.

### Testing helpers

- `InMemoryTransport::sent::<M>() -> Vec<M>` and `sent_envelopes()`: what was dispatched to it.
- `worker.run_until_idle().await`: handles every message that is available now (including
  retries that are due) and returns, so tests are deterministic.
- Tests that need retries can use `RetryStrategy::exponential(n, Duration::ZERO, 1.0)`.

### Phase 1 example in `users-api`

- New domain port `UserEvents` (`async fn user_created(&self, user: &User)`) so the domain does
  not import the messenger; an infrastructure adapter dispatches `UserCreated` through the bus.
- `UserService::create_user` publishes the event **after** the commit. Until phase 2 this is not
  atomic: if the dispatch fails the user exists without the event (documented limitation).
- New `Mailer` port with a `LogMailer` adapter (logs via `tracing`) and a `SendWelcomeEmail`
  handler on an `async` in-memory transport.
- `main.rs` runs the server and one worker in the same process with a shared shutdown signal.
- Tests: unit tests in the crate for routing, sync dispatch, retries, failure transport,
  `handled_by`, panics and validation panics; an E2E test that creates a user, asserts
  `UserCreated` was sent, runs `run_until_idle` and checks the fake mailer.

### Phase 2 outline: `kaze-messenger-postgres`

Designed in detail in its own spec before it is built. The shape:

- Table `messenger_messages` (id, queue_name, name, body jsonb, headers jsonb, attempts,
  handled_by, last_error, created_at, available_at, delivered_at), created by a migration the
  crate exposes.
- `receive` claims one message with `UPDATE ... WHERE id = (SELECT ... FOR UPDATE SKIP LOCKED
  LIMIT 1) RETURNING *`, so several workers never take the same message; messages delivered but
  never acked are redelivered after a `redeliver_timeout`.
- `LISTEN/NOTIFY` wakes idle workers immediately instead of polling.
- **Outbox:** `PgTransport::send_in(&mut transaction, envelope)` writes the message in the same
  transaction as the domain change, so in `users-api` `UserCreated` exists if and only if the
  user was committed. The `PgUnitOfWork` gets an outbox, and `UserService` stops publishing
  after the commit.

## Decided

- Approach B, as a separate crate `kaze-messenger`; PostgreSQL as a second crate in phase 2
  (user).
- Everything in "Design" above is the assistant's proposal; the user approved approach B on the
  basis of the summary in the conversation (API sketch, at-least-once, retries + failure
  transport, startup validation, two phases).

## Left to the builder

- Internal structure (modules, how type erasure of handlers is done).
- Exact error types and their `Display` messages, within the `Kaze messenger:` convention for
  startup panics.
- How `InMemoryTransport` stores delayed messages, as long as ordering by `available_at` and
  wake-ups hold.
- README section and `CHANGELOG` entry wording.
