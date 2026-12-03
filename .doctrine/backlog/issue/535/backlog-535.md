# ISS-535: Unreachable reservation remote aborts id minting without naming the fallback

<!-- Backlog item body — context, detail, links. The structured, queried fields
     live in the sister `backlog-NNN.toml`; this prose is free-form and is never
     structurally parsed (the storage rule). -->

## What

New-entity verbs (`backlog new`, `knowledge new`, `revision new`, `memory record`)
allocate ids by fetching the git reservation remote. When the remote is
unreachable (offline, refused ssh key, or a jail whose ssh wrapper is missing)
the verb aborts and creates nothing. The refusal does not name the local
fallback (`DOCTRINE_RESERVATION_FALLBACK=1`) or its cost: a locally allocated id
can collide once the remote returns.

## Evidence

6 records, 3 client repos (oubliette, satan, deck_of_dwarf), 2026-10-18 to
2026-10-30; 3 `blocked`. Work that should have become entities was carried in
prose instead.

## Relation to ISS-319

ISS-319 is the same seam failing the other way: an unreachable *trunk ref*
lets allocation fail open from a partial view. Both need one stated policy for
an unreachable reservation source: refuse, and name the escape and its
collision tradeoff. Fix together if taken together.

## Fix sketch

1. Refusal names the fallback and the collision risk.
2. Decide whether the fallback is advertised in `--help`.
3. Maintainer option (2026-12-03): change the shipped default to

   ```toml
   [reservation]
   allow-local-fallback = true
   reach = "local"
   ```

   Open question before adopting it: whether local-first allocation is a safe
   default, given the collision risk when the remote returns.

Origin: IMP-528 theme `id-reservation-requires-reachable-git-remote`.
