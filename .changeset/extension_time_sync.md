---
default: patch
---

# Reliable time sync in the browser extension

The extension now declares access to the two time services it uses,
timeapi.io and worldtimeapi.org, so it can correct codes when your device
clock is wrong. Your browser may ask you to accept this new permission when
the extension updates. If one service hangs, the extension tries the other;
if both fail, it keeps the last known correction.
