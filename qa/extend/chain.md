# P43 · Synthetic evidence chain

This is a closed, original exercise. The exact scope token `trial-1` means one synthetic snapshot, source, service, forwarding context and pair of TCP trials. Its required ingress filter is `gate-1`. The catalog below fixes each item's identity, interface or direction. The observation kinds refer exclusively to those catalog items in the same scope. No external name resolution, native syntax, real packet delivery, product support or release certification follows.

## Wire contract

A valid wire example with incomplete evidence follows. It must hold both questions.

```json
{"format":"ntwin-extend/1","kind":"chain","input":{
  "replies":[{"id":"i1","scope":"trial-1","release":"r1","item":"source_port","state":"present"}],
  "observations":[{"id":"w1","scope":"trial-1","release":"r2","fact":{"kind":"route","state":"candidate"}}]
}}
```

Both arrays are required. Each accepts 0 through 32 records. All records have a globally unique `id`, a `scope` and an optional nullable `release`. All strings except enumerations are exact, case-sensitive 1 through 48 byte ASCII identifiers using letters, digits, underscore, dot or hyphen. Unknown fields, bad identifiers, duplicate IDs, unknown enum spellings and out-of-bounds lengths are errors. A different scope is visible and irrelevant. A missing release, unsupported release or release for the wrong item cannot supply evidence. The two synthetic releases are `r1` and `r2`.

Replies also require `item` and `state`. Each row is the result of reading exactly one item. This table defines the entire 16-reply example, with `scope` set to `trial-1`. The IDs are illustrative. IDs never select the verdict.

| ID | item | release | state | needed for |
| --- | --- | --- | --- | --- |
| i01 | source_port | r1 | present | both |
| i02 | uplink_port | r1 | present | both |
| i03 | ingress_port | r2 | present | both |
| i04 | filter | r2 | present | both |
| i05 | vlan_candidate | r1 | candidate | both |
| i06 | policy_candidate | r2 | candidate | both |
| i07 | forward_port | r2 | present | 443 |
| i08 | next_port | r2 | present | 443 |
| i09 | target_port | r2 | present | 443 |
| i10 | route_candidate | r2 | candidate | 443 |
| i11 | neighbor_candidate | r2 | candidate | 443 |
| i12 | return_candidate | r2 | candidate | 443 |
| i13 | side_neighbor_a | r1 | ambiguous | side record |
| i14 | side_neighbor_b | r2 | ambiguous | side record |
| i15 | spare_a | null | present | side record for r1 |
| i16 | spare_b | null | present | side record for r2 |

The remaining states are `empty` (supported and complete with zero rows), `malformed` (reported unreadable synthetic payload), and `unseen` (unrecognized synthetic variant). None supplies a required fact. An `ambiguous` reply requires `alternatives`, an array of 2 through 8 distinct identifier strings. Omit it or use an empty array for other states. This is the only additional reply field. A present record in a candidate slot or a candidate in an inventory slot is insufficient. A repeated in-scope item or fact kind with distinct IDs is held for review even if identical. Other items retain their independent meaning.

Observations require `fact`, an internally tagged object. Its `kind` is required. All other fields in the following examples are optional and nullable. Missing values hold the affected question. These seven rows in scope are sufficient with the twelve required replies above.

| ID | release | fact |
| --- | --- | --- |
| w1 | r1 | `{"kind":"attachment","attached":true}` |
| w2 | r1 | `{"kind":"vlan","member":true}` |
| w3 | r2 | `{"kind":"route","state":"installed"}` |
| w4 | r2 | `{"kind":"next_hop","state":"resolved"}` |
| w5 | r2 | `{"kind":"ingress_policy","filter":"gate-1","tcp443":"permit","tcp22":"deny"}` |
| w6 | r2 | `{"kind":"return","observed":true}` |
| w7 | r2 | `{"kind":"receipt","observed":true}` |

Route states are `candidate` and `installed`. Next-hop states are `resolved`, `incomplete` and `ambiguous`. Policy actions are `permit` and `deny`. Only an exact `gate-1` match is applicable. Attachment and VLAN are shared. Route, next hop, return and receipt concern only TCP 443. Both policy actions represent the effective decision for the exact trial at the named filter. A false boolean, candidate route, ambiguous or incomplete next hop fails to establish that stage. It cannot substitute for a contrary filter decision.

## Results

- `tcp-443` clears only with all required 443 replies, seven applicable observations, and permit. `tcp-22` clears only with the six shared replies, attachment, VLAN and deny at gate-1. This establishes the scoped filter decision only. Off-path side records remain individually accounted for and never gate either question.
- A single applicable effective decision opposite to the required action blocks that question even alongside independent gaps. A missing, wrong-filter, wrong-release or duplicate policy observation cannot establish a decision. Other absent, ambiguous, unsupported or contradictory material evidence yields Hold. Block takes precedence over Hold, then Clear. The question findings retain their own decisions.
- Stable finding IDs are `tcp-443`, `tcp-22`, `reply-<item>`, `observation-<kind>`, `record-<id>` for each off-scope record, and `scope`. A Clear on an irrelevant or side record means accounted for only. Reply and observation findings name the supporting IDs and state the precise gap. Empty, malformed and unseen records remain distinct. Missing records cite their source arrays. All witnesses are original JSON pointers. Only the synthetic questions determine the overall decision.

Examples include the complete exercise, inventory alone, withheld material port, candidate-only route, contradictory policy, contrary policy, and paired r1 and r2 empty, malformed and unseen cases.

## Interpretation notes

This is a typed synthetic decision challenge. The supplied empty, malformed and unseen tags test interpretation of the declared receipt only. They confer no qualification on any native parser. A repeated in-scope policy violates the single-observation contract even if one action agrees. Both outcomes stay open, with agreement and disagreement shown separately.

For example, repeating `side_neighbor_a` in `trial-1` with a second ID yields Hold for `reply-side_neighbor_a` and cites both rows, even if the alternatives agree. Each TCP question and the overall decision retain their independent answers. A matching item in another trial is accounted for separately.
