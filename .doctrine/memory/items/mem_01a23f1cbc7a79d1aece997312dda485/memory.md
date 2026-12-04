In `src/comparison/resolve.rs`, supersession (R2/R3) is applied before the
domain/lens gating (R4+), and `supersession_effects` skips tombstoned
holders. Consequences:

- A row in one domain can retire a row in another (an estimate row with
  `--supersedes <value-anchor-uid>` retires that value anchor).
- `compare withdraw` of a superseding row revives the row it superseded.
- Priority-domain rows resolve `InertDomain`; `prefer-first` maps to them.

So "what did this write change?" cannot be answered from the verb or its
row's domain. Diff row resolution statuses between a pipeline before the
write and one built in memory from the same read plus the write's own
session (`pipeline_from_sessions`) — SL-288 design sec-3. Re-reading disk
after the write would also attribute concurrent sessions to it.
