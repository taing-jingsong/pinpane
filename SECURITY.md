# Security

## Reporting a vulnerability

Please don't open a public issue. Use **Security → Report a vulnerability** on
[the repository page](https://github.com/taing-jingsong/pinpane/security/advisories/new). Include your
macOS version, the Pinpane version and the steps to reproduce it. Only the latest release gets fixes.

## What Pinpane can access

- **Screen Recording**: to show live copies of windows. Frames stay in memory; Pinpane doesn't save or
  send them, and has no network code.
- **Accessibility** (optional): to jump to the source window, scroll it and press buttons in it.
- **Apple Events** (optional): to find and control videos in Chromium browsers.

The background process listens on a Unix socket in your private temporary folder and only accepts
connections from your own user. Programs running as you can therefore control it.
