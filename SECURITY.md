# Security Policy

## Supported versions

Lumen is pre-1.0. Security fixes land on `main` and ship in the next release;
only the latest published release receives fixes.

| Version                 | Supported |
| ----------------------- | --------- |
| Latest release (`0.x`)  | Yes       |
| Older releases          | No        |

This covers the `lumen-cli` crate, the `lumen-wasm` npm package, the VS Code /
Open VSX extension, and the hosted docs and playground at
<https://alliecatowo.github.io/lumen/>.

## Reporting a vulnerability

Please **do not** open a public issue, discussion or pull request for a
suspected vulnerability.

Report it privately through GitHub:
**[Report a vulnerability](https://github.com/alliecatowo/lumen/security/advisories/new)**
(Security tab → "Report a vulnerability").

If that form is unavailable to you, open an issue titled
"Security contact request" with **no details**, and a maintainer will
arrange a private channel.

Please include:

- the affected component and version (or commit),
- steps or a minimal Lumen program that reproduces the issue,
- the impact you expect (for example, sandbox escape, arbitrary file access,
  denial of service in the compiler or VM).

## What to expect

- Acknowledgement within 7 days.
- An initial assessment and planned fix timeline within 14 days.
- Credit in the advisory and release notes, unless you prefer otherwise.

Please give us a reasonable window to release a fix before public disclosure.
