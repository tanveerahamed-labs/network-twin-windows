# Operation · offline read attribution

Kind `operation` checks one saved read for compatibility with a fixed synthetic exercise card. The input supplies claims only. A match establishes no independent acquisition or capture time, real job, current grant or attempt identity. Nothing here grants access, dispatches a request or closes a source population. The separate `reader` study still checks file statements only.

## Public wire contract

Use this complete Ribbon example. For Prism, replace `input.read` with the **input object** of the existing `reader/prism-counters` example. Keep both native rows and the final LF. The shorter one-row Prism file in [reader.md](reader.md) is a valid file but a different object.

```json
{
  "format": "ntwin-extend/1",
  "kind": "operation",
  "input": {
    "card": "bay7-read",
    "environment": "synthetic",
    "tenant": "training",
    "actor": "learner",
    "work": "review-7",
    "generation": 1,
    "grant_id": "grant-7",
    "purpose": "lane-review",
    "read": {
      "review_tick": 28,
      "grant": {
        "from": 10, "until": 30,
        "source": {
          "vendor":"Lumen","family":"Ribbon","release":"3.2","role":"lane-table","method":"text-file","encoding":"utf8","interpretation":"r1","features":["lanes","wide"],"deviations":[],
          "operation":"lane-list","argument":"all","privilege":"reader",
          "target":"bay7","observer":"learner","context":"north","scope":"c2","revision":"cut8"
        }
      },
      "receipt": {
        "tick": 20, "outcome":"finished", "length":66,
        "sha256":"12cfe4220d9161dd9871b4713e7f00a258447508e8e087fecd99ec736cd4d916",
        "source": {
          "vendor":"Lumen","family":"Ribbon","release":"3.2","role":"lane-table","method":"text-file","encoding":"utf8","interpretation":"r1","features":["lanes","wide"],"deviations":[],
          "operation":"lane-list","argument":"all","privilege":"reader",
          "target":"bay7","observer":"learner","context":"north","scope":"c2","revision":"cut8"
        }
      },
      "payload":"RIBBON 3 bay7 north c2 cut8\nLANE ja4 open 9007199254740993\nSEAL 1\n"
    }
  }
}
```

All objects are closed. Inside `input`, only `read` is structurally required. Its required `payload` and all other nested fields follow [the reader grammar and limits](reader.md). Other top-level claims and `card` may be omitted or null to represent missing evidence. `generation` is a u32. The other top-level values beside `read` are case-sensitive ASCII tokens of 1–48 bytes matching `[A-Za-z0-9][A-Za-z0-9_.-]*`. Unknown fields, duplicate keys, wrong types, invalid tokens, invalid digest syntax, malformed intervals and size violations are structural errors. There is no attachment mode.

## Installed exercise cards

The saved operation receipt asserts the environment, tenant, actor, work ID, attempt generation, grant ID and purpose at the top level. Both installed cards independently require `synthetic`, `training`, `learner`, `review-7`, `1`, `grant-7` and `lane-review` in that order. Each card requires the carried grant period to equal **[10,30)** exactly. Both receipt and review ticks must lie in that interval, with receipt tick no later than review. The receipt must say `finished`. Neither the job labels nor the carried grant can change the installation.

Both source declarations must match the same permitted profile. Each card requires its own target, observer `learner`, context `north`, scope `c2`, revision `cut8`, role `lane-table`, encoding `utf8`, argument `all`, privilege `reader`, features exactly `lanes` and `wide` in either order, and no deviations. Only the lane ID, gate and octet counter in these exercise files are in scope.

| Vendor | Family | Release | Method | Interpretation | Operation |
|---|---|---|---|---|---|
| Lumen | Ribbon | 3.2 | text-file | r1 | lane-list |
| Umber | Prism | 5.0 | jsonl-file | p1 | lane-cards |

The original decoded UTF-8 payload and the receipt's length and digest must match the same installed object. Each bay8 file differs from its bay7 counterpart only in the header target.

| Card | Target | Profile | Bytes | SHA-256 |
|---|---|---|---:|---|
| bay7-read | bay7 | Ribbon | 66 | `12cfe4220d9161dd9871b4713e7f00a258447508e8e087fecd99ec736cd4d916` |
| bay7-read | bay7 | Prism | 205 | `c1bffa182bd1fb8517f2e181a3939c1a0d286da5e86fef04b6b46282d8be4c92` |
| bay8-read | bay8 | Ribbon | 66 | `6098e325ca5d5922107b2a96d5f25c3fbafb25011795d94100a7ca104c6b96d7` |
| bay8-read | bay8 | Prism | 205 | `b52326569515bc2d98b8d12cfc108fb445c9baeb9dfeb35c09b42544ee8d77af` |

## Synthetic assignment

`review-7` generation `1` names one synthetic batch shared by all four permitted files. Within that batch a sub-operation is identified by the installed card and target, full dialect and operation, original object length and SHA-256, and exact grant period [10,30). The card also fixes the source context and job labels above. For example, the two bay7 files share their work ID but have different dialects and digests. A clear report names the specific assignment in `operation-attribution`. A held or blocked report assigns none.

The tick checks compare supplied numbers with each other and with the installed window. They cannot independently date the capture, prove a grant is current, establish that a worker ran or distinguish a retry from a replay. Repeating a compatible file produces the same exercise assignment.

## Expected decisions

- **Clear** requires every comparison and the nested file review to clear. Corroboration extends only to compatibility with this synthetic assignment.
- **Hold** withholds attribution for missing evidence, an unsupported card, or partial or failed completion when no contradiction is present. An absent card and an unrecognized card are recorded separately. Without a known card the file review still runs.
- **Block** preserves every established contradiction even beside missing evidence. For a known card, any supplied source field outside its two permitted combinations contradicts that card. For example, a changed release on both declarations holds `reader-profile` as unsupported and blocks `operation-source`. A different environment, grant, work generation, period or original object also blocks. Recalculating the receipt cannot admit edited bytes. A contradictory nested review blocks even without an installed card.

For the two-profile comparison, open `ribbon-table` and change **only** `card` to `bay8-read` as in `other-target`. The same file observations remain visible. Only the bay7 card covers the read. The comparison also works with `prism-counters`.

The object comparison preserves evidence even if the source check has already blocked. Each recognized vendor, family, release, method, interpretation or operation on either declaration constrains the file dialect. A conflicting scope cannot remove that constraint. Mixed dialect claims block correspondence. With no recognized dialect identifier a byte match alone holds correspondence. A length or digest that contradicts every permitted object still blocks. The full source comparison independently reports disallowed or missing fields.

To check this separation, keep both Prism declarations but substitute the Ribbon payload and its receipt length and digest. `operation-object` blocks. Change both declared scopes to `other` and the object still blocks. Restore the Prism object and its receipt fields while retaining the wrong scopes. The object clears, while `operation-source` and attribution still block.

Stable findings are `operation-card`, `operation-job`, `operation-period`, `operation-source`, `operation-object` and the combined `operation-attribution`. The `reader-*` findings retain the nested reader's decisions and native offsets. Their evidence pointers begin at `/input/read`. A clear `reader-population` describes the rows and frame of the supplied file only. The nested `reader-scoped-total` also checks the training declarations, timing, attribution, original bytes and completion. The card checks remain independent. A separate predicate-level witness would be required to close any source population.

In `expired`, the readable file clears `reader-population` while the deadline blocks `reader-scope`, `reader-scoped-total` and operation attribution. In `partial`, the same file clears row completeness while the receipt holds the scoped total and attribution. Both examples preserve the original row under `/input/read/payload`, display **Unavailable** for **Scoped lane total** and assign no synthetic sub-operation.
