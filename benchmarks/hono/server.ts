import { Hono } from "hono";

const HELLO = "Hello, World!";
const app = new Hono();

// Hono runs middleware in registration order, so they go before the route.
for (let i = 0; i < 5; i++) {
  app.use("/mw/*", async (_c, next) => {
    await next();
  });
}

app.get("/plaintext", (c) => c.text(HELLO));
app.get("/json", (c) => c.json({ message: HELLO }));
app.get("/users/:id", (c) => c.json({ id: Number(c.req.param("id")), name: "Ada" }));
app.post("/echo", async (c) => c.json(await c.req.json()));
app.get("/mw/hello", (c) => c.text(HELLO));

export default {
  port: Number(process.env.PORT ?? 3000),
  fetch: app.fetch,
};
