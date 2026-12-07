# Security policy

## Supported versions

Kaze is experimental (`0.x`). Only the latest release on `main` receives security fixes.

## Reporting a vulnerability

Please **do not** open a public issue.

Report it privately through GitHub: go to the repository's **Security** tab and choose **Report a vulnerability**. Include:

- the affected version or commit;
- a description of the issue and its impact;
- steps or a minimal program to reproduce it.

You should get a reply within a few days. Once a fix is ready, we will publish an advisory and credit you, unless you prefer to stay anonymous.

Areas we care about most: path traversal or symlink escapes in `serve_static`, request body limits and timeouts, panics that escape `catch_unwind`, and internal details (such as missing dependency names) leaking to clients.
