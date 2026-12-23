# Reader · original offline lane reports

Kind `reader`. This checks one synthetic file against a pair of inert declarations. Nothing in the file can authorize a session. A clear result covers only what the supplied training file reports about the named lanes. It establishes no device state, whole-network census, real identity, grant authenticity or equipment compatibility.

## Full example

```json
{
  "format": "ntwin-extend/1",
  "kind": "reader",
  "input": {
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
      "tick": 20, "outcome":"finished", "length":66, "sha256":"12cfe4220d9161dd9871b4713e7f00a258447508e8e087fecd99ec736cd4d916",
      "source": {
        "vendor":"Lumen","family":"Ribbon","release":"3.2","role":"lane-table","method":"text-file","encoding":"utf8","interpretation":"r1","features":["lanes","wide"],"deviations":[],
        "operation":"lane-list","argument":"all","privilege":"reader",
        "target":"bay7","observer":"learner","context":"north","scope":"c2","revision":"cut8"
      }
    },
    "payload":"RIBBON 3 bay7 north c2 cut8\nLANE ja4 open 9007199254740993\nSEAL 1\n"
  }
}
```

All objects are closed. Only `payload` is required. Every other field may be omitted or null for incomplete evidence. Numeric wire fields are unsigned 32-bit integers. Each scalar string except payload and digest is a case-sensitive ASCII token of 1–48 bytes matching `[A-Za-z0-9][A-Za-z0-9_.-]*`. Features and deviations are arrays of up to 12 distinct tokens each, compared as unordered sets. The digest is exactly 64 lowercase hex digits. Structural errors, invalid tokens, duplicate list entries, invalid digest syntax, an empty or reversed grant interval, and limit violations return an error from validation. A payload may contain up to 32768 UTF-8 bytes, 98 physical lines and 1024 bytes per line excluding line terminators. Native file defects within these limits are findings. Empty payload is missing evidence.

## Supported source keys

Both profiles use `role=lane-table`, `encoding=utf8`, `argument=all`, `privilege=reader`, `features=["lanes","wide"]`, `deviations=[]`. Target, observer, context, scope and revision are independent tokens with no default. The revision identifies the specific supplied cut, distinct from the software release.

| Vendor | Family | Release | Method | Interpretation | Operation |
|---|---|---|---|---|---|
| Lumen | Ribbon | 3.2 | text-file | r1 | lane-list |
| Umber | Prism | 5.0 | jsonl-file | p1 | lane-cards |

A complete source key on the receipt chooses the reader. Missing or unsupported combinations hold interpretation. The grant and receipt must agree on every supplied source field, even for unsupported profiles. Receipt tick and review_tick must both be within the half-open grant interval [from, until), and receipt tick cannot be later than review_tick. Each known bound applies independently. Length and SHA-256 refer to the original UTF-8 bytes of the decoded payload string, including every line terminator. The only completion outcome is `finished`. Other outcomes such as `partial` and `failed` hold coverage.

## Native file grammars

Both files use LF or CRLF, with an optional final line ending. No blank lines, paging, prologue, suffix or implicit footer. The first line must match the selected profile and declare target, context, scope and revision in that order for Ribbon and by field name for Prism. Without a matching dialect no rows are inferred. Header values disagreeing with the receipt block attribution. A footer must be the last physical record and state the number of physical data rows, including repeats. A wrong count on an otherwise well-framed file blocks. A complete empty file contains its header and a zero footer only. A missing footer or broken record holds closure. No summary count supplies a row.

A blank or whitespace-only line breaks the frame. It keeps its original line number and byte range as a rejection and contributes no row. A malformed nonblank body line still occupies a candidate data line. Its rejection holds row completeness even if the terminal count matches the number of candidates. When lines are rejected, a count discrepancy alone cannot prove a contradiction. The frame holds on that discrepancy. Independent contradictions, such as conflicting observations of one lane, still block.

Ribbon has literal single spaces, no indentation or trailing spaces. Each row is `LANE <id> <open|shut> <octets>`, framed by `RIBBON 3 <target> <context> <scope> <revision>` and `SEAL <count>`. Unsigned decimal text may use leading zeroes. Prism is JSON Lines with exactly the following keys per line. Keys may be reordered, with horizontal JSON whitespace allowed. Use literal, unescaped ASCII token strings. No repeated or extra keys, arrays, nested objects, embedded text or value coercion. `gate` is `on` or `off`. `octets` may be a decimal digit string, including leading zeroes, or an unsigned JSON integer. `end` must be an unsigned JSON integer.

```jsonl
{"schema":"prism-5","target":"bay7","context":"north","scope":"c2","revision":"cut8"}
{"lane":"ja4","gate":"on","octets":"9007199254740993"}
{"end":1}
```

This second payload with the final LF is 151 bytes and has SHA-256 `3f538d0d0bb764c78957b7e91fb60787f2bb9dec7bc52a1e5b863a0b6e870767`. Change both source keys per the table. Native lane IDs follow the token rule. Octets and terminal counts have 1–20 digits and must fit u64 exactly. A lane's key is its case-sensitive ID within that file's scope. Open and on normalize to open, shut and off to shut. Equal normalized duplicates hold uniqueness. Conflicting duplicates block the lane. Independent valid rows stay visible as file observations alongside any hold or block. Native locators use physical line numbers from 1 and UTF-8 byte ranges [start,end) from 0 inside the decoded payload, including quotes on native JSON strings. The outer witness points to the original payload string.

## Decision and stable finding IDs

Severity is the maximum of all findings. Clear requires a supported complete key, matching current training declarations and bytes, successful outcome, fully framed input and unique valid rows, possibly zero. A hold means incomplete evidence, unsupported interpretation, rejected rows or duplicate coverage. A block identifies a concrete contradiction even if another check holds. Native data defects never cause a fallback to another reader.

- `reader-profile` covers the receipt source key. `reader-scope` covers grant, receipt and timing. `reader-bytes` covers digest and length. `reader-outcome` covers receipt completion.
- `reader-header` covers native dialect and attribution. `reader-frame` covers the terminal witness and count. Native checks require a selected reader. Row and frame checks require the matching header grammar.
- `reader-population` covers row completeness in the supplied file. A complete frame with one valid row per lane ID clears, as does a header followed by a zero footer. Unreadable files, incomplete frames, rejected lines and agreeing repeats hold. Conflicting rows or a proven count contradiction block. After the header grammar is recognized, a disagreement over its attribution affects the scoped review separately.
- `reader-scoped-total` combines every reader check and carries the overall verdict. Only a clear result here supports a numeric **Scoped lane total**. Both findings point first to the original payload and retain the input context.
- `reader-row-<id>` identifies a single lane, including duplicate and conflict evidence under the same ID. `reader-reject-<line>` records a rejected native line. The number in a reject ID refers to its original physical location. All source fragments remain in the original payload.

## When a second file starts

The reader accepts one frame per payload. If a complete header from either registered profile appears inside the body, the first frame stops there. The reader preserves earlier valid observations. The interrupting header and every following line receive individual rejection locations. A later row or terminal count cannot be attributed to the first frame. The reader never switches profiles mid-file. A foreign header must occupy its own physical line and satisfy its full native grammar, including all four attribution fields. Fragments, annotations and embedded text from the other grammar remain ordinary rejected lines. They cannot erase an independently readable later row. Existing safeguards for a repeated header marker in the selected grammar remain in force.

## Reading counts

**Payload bytes** always measures the supplied UTF-8 file data. If the source profile is incomplete or unsupported, or if its first header is missing or unrecognized, the summary states the limitation first. No body was interpreted. All row and lane metrics display **Unavailable**.

When the body was read, **Valid native rows**, **Distinct lane IDs**, **Rejected lines**, **Repeated lane IDs** and **Conflicting lane IDs** describe the file preview. These counts can be useful even when a declaration conflicts, an observation failed or the file ended early.

**Scoped lane total** gives the number of distinct lanes only when the whole training review is clear. A zero here requires a supported header, a zero terminal count and complete, consistent declarations. A hold or block displays **Unavailable**, even when the preview contains zero readable rows. None of these counts establishes a real system's inventory.

For example, change only `review_tick` in the Ribbon example to `30`. The file still has one readable row and `reader-population` clears. The upper bound excludes tick 30, so `reader-scope`, `reader-scoped-total` and the overall review block. Restore tick 28 and change only the receipt outcome to `partial`. The same file still clears row completeness, while `reader-outcome`, `reader-scoped-total` and the review hold. The scoped total is **Unavailable** in both cases.
