---
name: k0an-whats-wrong
description: Answer "what's wrong?", "why is X broken?" or "anything I should know about?" for a k0rdent installation. Finds every problem, groups them by root cause and explains them, without changing anything.
---

# What's wrong

1. Run the sweep in `k0an-fleet-health` (blocks 1–6 at least).
2. Group the findings by **cause**, not by object: one broken ServiceTemplate makes every ClusterDeployment that uses it fail; one expired credential breaks every cluster of that provider; one NotReady node fails every pod on it. Look for the shared template, credential, provider, node or namespace.
3. For each cause, follow the matching skill just far enough to quote the message that proves it:
   `k0an-cluster-not-ready`, `k0an-service-not-deployed`, `k0an-pod-failure`, `k0an-node-not-ready`, `k0an-sveltos-troubleshoot`, `k0an-capi-troubleshoot`, `k0an-flux-troubleshoot`.
4. Answer as: a one-line overall verdict; then per cause — what is wrong, the evidence (quoted), what is affected (count and names), the fix. Put the most severe first.

Change nothing. If a fix is a change, describe it and offer to make it (`k0an-safe-change`).
