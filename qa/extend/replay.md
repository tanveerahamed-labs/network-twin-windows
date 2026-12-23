# Replay · J in W · R33

This reader tests just the saved X non-delivery predicate and the independent guest denial at G from §36C. It computes both sides from synthetic declarations. No stored decision, stored failure, installation, observed delivery, listener or service result is an input.

## Wire contract

```json
{
  "format":"ntwin-extend/1",
  "kind":"replay",
  "input":{
    "exclusions":["equipment","operating_systems","other_transports","physical_effects","other_obligations"],
    "facts":[
      {"id":"01","realm":"W","statement":"x_restriction"},
      {"id":"02","realm":"W","statement":{"x_sender":{"address":"192.0.2.30","tcp_port":5432}}},
      {"id":"03","realm":"W","statement":{"b_terminal":{"address":"198.51.100.20","tcp_port":51000,"interface":"database_facing"}}},
      {"id":"04","realm":"W","statement":{"x_path":{"egress":"H","rewrite":false}}},
      {"id":"05","realm":"W","statement":{"prior":{"side":"baseline","action":"permit"}}},
      {"id":"06","realm":"W","statement":{"prior":{"side":"candidate","action":"permit"}}},
      {"id":"07","realm":"W","statement":{"h":{"side":"baseline","d":"deny","x":"deny"}}},
      {"id":"08","realm":"W","statement":{"h":{"side":"candidate","d":"permit","x":"permit"}}},
      {"id":"09","realm":"W","statement":"guest_restriction"},
      {"id":"10","realm":"W","statement":{"g_ingress":{"action":"deny"}}},
      {"id":"11","realm":"W","statement":{"h_outcome":{"side":"candidate","x":"permit"}}},
      {"id":"12","realm":"Z","statement":{"h":{"side":"candidate","d":"deny","x":"deny"}}}
    ]
  }
}
```

All object fields shown are required, with no unknown fields. Missing observations are represented by omitting entire facts. Facts can be empty. At most 48 facts, with globally unique IDs of 1–40 ASCII letters, digits, hyphens or underscores. Realm is exactly W or Z. Only W is in scope. Z is an independent synthetic realm, never a substitute. The exclusions array is an unordered set of exactly the five tokens shown. Reject any altered scope or malformed shape. No input fields allow broadening this replay.

The example shows every statement variant. Unit statements are literal strings. Each other statement has one tag with exactly the fields shown. Address, interface and egress are strings of 1–48 printable non-space ASCII characters. Ports are nonzero unsigned 16-bit integers and rewrite is boolean. Only the exact sender, terminal and path values shown support the saved predicate. Other bounded values leave that identity or path unsupported.

The side is baseline or candidate. Every action, d or x is permit or deny. A prior statement is the complete set of upstream controls for X on that side summarized as one gate. Permit continues to H, deny stops earlier. The path binds that gate to the single disputed stateless egress H and the remaining complete path to B without rewriting. An h statement gives both entries of that side's complete H action table. D identifies the replacement and grants no separate conclusion about D. An h_outcome states the effective X action at that same H, independent of the table. It can support the X action but cannot establish the table identity for R33. G is a separate unchanged guest ingress gate. No X input can establish G or conversely.

## Decisions and independent reproduction

Read W facts afresh by role and side, ignoring array order. Agreeing repetitions reinforce the same observation. Conflicting identity, path, prior, effective X action or G facts withhold the affected result. Disagreement on D alone withholds exact table identity, while the common X outcome still applies. Missing baseline evidence cannot erase a witnessed candidate failure. Denial at a known prior gate needs no later H action.

* x-isolation requires the X restriction in W, the exact endpoints and the supported path. It is Block for modeled candidate delivery to the prohibited terminal, Clear for modeled non-delivery and Hold when the restriction or candidate evidence is unresolved.
* guest-control is Clear for a verified guest restriction and ingress deny, Block for an ingress permit against that restriction, Hold for missing or competing evidence.
* first-divergence compares X actions independently of whether an X restriction was supplied. The exact sender, terminal and path must still be bound in W. A known change at the prior gate precedes H. If both prior gates permit, both exact H tables and consistent X actions are required. Clear means the comparison can be made. Otherwise the finding is Hold. The comparison does not by itself authorize a change.
* replay-scope states the fixed exclusions. Only a complete comparison and both Clear obligations can return Clear. Any Block dominates Holds. Invalid shapes produce an error before assessment.

For the document above, the independent reader should resolve both prior gates to permit, baseline H to deny and candidate H to permit. The first changed X action is H, the failed restriction is X at B's database-facing interface and G still denies. Overall Block. For a clean replay, minimize, encode the returned input in a fresh envelope, reopen in another process with no cached outputs and evaluate again. Rebuild all lookups from the retained facts. Compare semantic witness IDs, obligations, terminal, first changed stage, control and exclusions. Byte offsets and array positions may change.

Minimization accepts only the reproduced broad failure with both exact rule tables, permitting prior gates and a proven G denial. Try deleting each fact in ascending ASCII ID order. Keep a deletion only if the same proof survives. Retain the exclusions. The example retains 01 through 10. This is deletion-minimal for those predicates, without any claim of global optimality. Withdrawal filters every candidate h and h_outcome from the input, including equivalent repetitions. Reopen that result separately. For the example and its minimized form X and the comparison become Hold, G remains Clear and overall Hold. Prior and baseline evidence stay intact. No new question is supported.

## Interpretation notes

Remove only fact 01 from the wire example. Facts 02 through 08 still establish the first change at H, so first-divergence and guest-control are Clear. X isolation and the overall decision are Hold because the requirement is missing. Minimization must refuse the case. A restriction in Z cannot fill this gap. If fact 08 is also removed, fact 11 alone cannot establish the candidate table and first-divergence becomes Hold.

The primary question includes the baseline comparison as well as the X and G obligations. A known change at the prior gate can locate the first divergence even if a later H table is unknown. The optional --withdraw-w operation retains Z unchanged, unlike full candidate withdrawal. Withdrawal never changes the selected source file.
