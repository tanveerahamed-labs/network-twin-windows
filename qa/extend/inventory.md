# Inventory and selective refresh

One offline synthetic review of interface tables. R29 asks whether the scoped census closes. R12 optionally asks whether a selective successor has the same answers as a separately supplied full successor. Nothing here contacts a source, authenticates a grant, proves independent authorship or establishes live forwarding. A controller statement and a device statement occupy different scopes even when they name the same subject.

## Input

Use exactly the keys shown in these definitions. All arrays may arrive in any order. All text tokens except the listed enums are case-sensitive ASCII letters, digits, underscores, hyphens or dots, 1 to 48 bytes. Unsigned integers only. Times and ages use synthetic seconds. An optional field accepts null or omission.

- Input has `scopes` (1 to 8 Scope records), `original` (Cut), optional `refresh` (Refresh).
- Scope has `id`, `origin` (device, controller or unsupported), `issuer`, `subject`, `context` and `max_age` (u32). A scope freezes the issuer, origin, subject, context and unfiltered interface predicate. Scope IDs and the four-part source identity are unique.
- Cut has `at` (u32) and `tables` (array of Table). An absent table is represented by no entry for its scope.
- Refresh has `at` (u32 strictly after original), `replace` (1 to 8 distinct roster IDs), `replacements` (array of Table) and optional `reference` (array of Table). A replacement targets one whole scope. The independent reference must cover every scope, including inherited scopes.
- Table has `scope` (roster ID), `receipt` (unique acquisition token), `epoch` (index generation token), `snapshot` (stable page token), `observed` (u32), `view` (full, filtered, denied, unsupported, failed or partial), optional `reported` (u32 distinct interface count) and `pages` (0 to 8 Page records). Each table array accepts at most 8 entries. Duplicate declarations for one scope remain disputed. The same receipt cannot prove two acquisitions.
- Page has `number` (u8, 1 to 8), `snapshot`, `terminal` (boolean) and `rows` (array of Row). There are at most 32 physical rows per table across all pages. A closed walk has exactly one of each page from 1 through the sole terminal page, all with the declared snapshot. An empty closed table still needs a terminal page.
- Row has `ordinal` (positive u16 original row locator, unique per receipt), `if_index` (positive u32), `port` (stable port token), `state` (up, down or unknown), optional `basis` (source reason token) and optional `depends_on` (Binding). Both the index and port must be unique inside one table. A locator is the receipt plus original ordinal, independent of array position. The outer reader also resolves actual input pointers to bytes.
- Binding has `scope` (roster ID), `epoch` and `if_index` (positive u32). Dependencies are observations about a required interface in one specified generation. A missing target, obsolete epoch, incomplete source or cycle leaves its explanation open. A known down state is an answer, not a failure of coverage.

## Complete wire example

```json
{
  "format": "ntwin-extend/1",
  "kind": "inventory",
  "input": {
    "scopes": [
      {"id":"edge","origin":"device","issuer":"node-a","subject":"box-a","context":"main","max_age":30}
    ],
    "original": {
      "at":100,
      "tables":[
        {"scope":"edge","receipt":"r1","epoch":"a","snapshot":"one","observed":99,"view":"full","reported":1,
         "pages":[{"number":1,"snapshot":"one","terminal":true,"rows":[{"ordinal":1,"if_index":7,"port":"p1","state":"up"}]}]}
      ]
    },
    "refresh": {
      "at":110,
      "replace":["edge"],
      "replacements":[
        {"scope":"edge","receipt":"r2","epoch":"b","snapshot":"two","observed":108,"view":"full","reported":1,
         "pages":[{"number":1,"snapshot":"two","terminal":true,"rows":[{"ordinal":7,"if_index":7,"port":"p2","state":"down","basis":"admin"}]}]}
      ],
      "reference":[
        {"scope":"edge","receipt":"r3","epoch":"b","snapshot":"three","observed":108,"view":"full","reported":1,
         "pages":[{"number":1,"snapshot":"three","terminal":true,"rows":[{"ordinal":2,"if_index":7,"port":"p2","state":"down","basis":"admin"}]}]}
      ]
    }
  }
}
```

## Decisions and stable finding IDs

If refresh is absent or null, the study evaluates the original cut alone. It emits one original finding per declared scope. It cannot emit a plan, candidate, binding, reference or comparison for a successor that was never requested. In contrast, a requested plan with no replacement is a real gap. Preserve the plan and the candidate findings for that case.

- `original-<id>`, `candidate-<id>` and `reference-<id>` report counts, source, time, receipt, index epoch and closure of each scope. The original is always assessed at its own cut. A replacement must have a newer observation than its original. Nonselected scopes keep their original observation and age again at the successor time. No fallback for missing, partial or failed replacements. A partial table never withdraws a port or establishes a total. The reference is assessed separately, never used to fill the candidate.
- `bindings-<id>` reports resets, stable bindings and scoped withdrawals where comparable. A new epoch discards all old bindings. A changed port at the same index in the same epoch is a contradiction. `plan` records selected scopes and any unsolicited replacement. `compare-<id>` compares typed facts (epoch, index, port, state), observation ages, dependency edges, computed gaps and derived explanation paths including source basis. Receipt labels, locators, snapshot tokens and physical pagination can differ across independent reports. A difference in only the basis or age still matters.
- **Clear** requires complete, current, undisputed evidence across all required scopes with resolved dependencies and, when requested, matching successor results. This measures evidence quality and equivalence, not interface health. **Hold** means unknown for missing or disputed evidence, duplicate keys, a cut outside the age window, unsuitable views, unsupported origins, invalid walks, unplanned receipts, missing dependencies, or unavailable independent comparison. No negative fact is inferred from such a gap. **Block** means a proven contradiction of same-epoch identity across closed cuts or a demonstrated semantic mismatch between comparable successor observations. A block in one scope survives an unrelated hold. Gaps caused solely by incomplete collection do not by themselves prove disagreement.
- Unknown keys, unlisted enums, malformed tokens, invalid bounds or time order, duplicate roster identities, invalid read sets and references outside the roster are input errors. The declared roster is the entire review budget. No inferred aliases, collection beyond the roster, source protocol parsing or persisted changes are supported.

## Interpretation notes

A same-epoch index dispute blocks reliance on that exact binding for dependent explanations. An omission from a replacement cut is a candidate change until an appropriate complete reference corroborates it.

After checking each successor against the original, compare the still-usable bindings in the two closed successor tables. If the same scope, epoch and index name different ports, both assignments are disputed even when the index never appeared in the original. The binding and comparison findings block. Each successor keeps its reported rows and count, but holds paths through the disputed index. Independent paths remain usable. A different epoch or an incomplete peer cannot establish this identity conflict. An assignment already rejected against the original cannot displace the corroborated assignment on the other side.

For example, if the original is empty and the successors assign `edge/b/7` to `p2` and `p3`, both raw observations can say down. A row at index 8 that requires `edge/b/7` still has an open explanation. The findings cite the two source rows and port fields. If many indices conflict, the binding finding lists the affected indices and retains complete pairs of examples within the witness limit.

An inherited receipt keeps any gap found at its original cut. For example, an observation at second 105 was unavailable for a cut at 100. At a successor cut of 110 its age is 5 seconds, but it still cannot establish the original census. The finding identifies the cut that failed and cites both cut times.

When one row is unresolved and another contradicts the reference, the comparison names the demonstrated disagreement and lists the open indices separately. An unknown state alone cannot establish a contradiction. An omitted or null basis differs from the literal token `unspecified`. The comparison cites each available row and the field that disagrees, including rows reached through dependencies. If a field is absent, its containing row supplies the witness. If a row is absent, the complete table supplies the witness.

Two observed rows can disagree on their declared dependency even when a different field is unknown. For example, in the index reset case, keep the state of the replaced east port open and add a reference dependency from the manager to edge index 7 in boot-2. The manager declarations differ, so both the manager comparison and the east path record the disagreement. The state stays unresolved. If two rows declare the same dependency but the next table is missing on one side, that gap alone leaves comparison open. It does not prove that the path ended.
