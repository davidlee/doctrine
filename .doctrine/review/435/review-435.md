# Review RV-435 — plan of SL-288

Adversarial-review ledger. Structured findings live in the sister
ledger toml; this prose companion carries the reviewer's framing.

## Brief

<!-- Pre-reading + lines of attack: what this review is probing, the invariants
     it must hold the subject to, and where the bodies are likely buried. Seeded
     at `review new`; the reviewer fills it before raising findings. -->

Review the SL-288 plan at `58704ccb0` against the locked design and RV-434 F-4.
Check literal quote fidelity, trace each governing commitment through its exits
and proofs, and read the design independently for requirements the extraction
missed. Challenge the proofs with concrete counterexamples at the scoring,
elicitation, and write-time disclosure boundaries. RV-436 owns sequencing.
