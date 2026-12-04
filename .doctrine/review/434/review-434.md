# Review RV-434 — design of SL-288

Adversarial-review ledger. Structured findings live in the sister
ledger toml; this prose companion carries the reviewer's framing.

## Brief

Raiser: codex. Subject: SL-288 design sec-1 through sec-8, managed design
revision 34, source at 2ed6cadf6.

Check that the shared value ladder preserves scoring, burndown, and the claim
display contracts. Trace each write from capture through the affected value
components and the post-write read. Check frontier membership, terminal
participants, the sizing tier, and what the queue's state and conflict count
claim. Compare the proposed REV with the current governing text. Challenge the
tests with cases that distinguish the proposed behavior from today's behavior.
