# Security

## Reporting a vulnerability

Please **don't** open a public issue for security problems. Use GitHub's private reporting instead: **Security → Report a vulnerability** on this repository. Include what you found, how to reproduce it, and what it could let someone do.

You'll get an answer as soon as possible. Once a fix is released, you can be credited in the release notes if you like.

## Supported versions

Only the latest release gets security fixes. Copies installed with the installer can update themselves from Settings › About.

## How Lite is built to stay safe

- **The app has no web view of its own.** Settings and the pop-up cards run as separate processes that close when you close them. They reach the app over a connection on your PC only, and it answers only callers that have a secret made new at each start.
- **No web pages inside Lite.** The pages it shows are its own. Buttons that open a web page use a fixed list of addresses and open your own browser.
- **Updates are signed.** An update is only installed if its signature matches the key built into the app.
- **No secrets in the app.** The one key it ships is the public one Feedback uses, which can only send us an email.
- **Release builds are made by GitHub Actions** from this source code. Each release lists the SHA-256 fingerprint of the installer so you can check your download.
