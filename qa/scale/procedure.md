# Resume an Orders investigation

Use this synthetic R08 study to answer two questions. Can the next engineer see this exact investigation and perform the requested operation? If so, what evidence would settle the next open check?

## Try the handover

Open `missing-b`. At 10:00 in West, the warehouse class needs permission at ingress for A and B. Rule G must independently deny guests. A and G pass. B lacks an effective policy, so the result is **Hold**. The next step asks the policy owner for B’s exact effective policy, attachment and source context at the selected cut. It stops there.

| Example | What to verify |
|---|---|
| `restored-b` | B now has an installed permit at source revision 2. Only B reopens. All three checks pass. |
| `contradiction` | Competing B summaries require installation state, observer identity and rule order. |
| `guest-violation` | The guest permit is a **Block** and leads the findings. B remains open. A denial by any rule other than G would also fail the named control. |
| `timer-only` | The unrelated timer changes the whole input fingerprint. No step reopens. |
| `view`, `approve`, `export` | Each uses its own fictional role and the exact saved evidence. No approval is recorded or exported file created. |
| `revoked`, `changed-step`, `expired` | All return the same **Access withheld** block. It says nothing about the underlying technical outcome. |

For a counterexample, start from `restored-b` and set `handover.resumed.b.effect` to `deny_other`. B should fail. Then change its `source` to `other_realm`. That record cannot establish the West action, so B returns to Hold. Changing the effect or source relative to the saved record requires a higher positive revision.

A declaration that replaces a record without increasing its revision fails input validation. A changed saved branch under its former digest or a changed resume submitted for view receives the same public refusal as a revoked grant. Even when the digest matches, an internally contradictory saved state fails validation. That refusal contains no evidence pointer, input identity or field preview. The public marker /access is a generic reason.

## Read the evidence

`handover.saved` preserves the selection, evidence, branch per step and reason to stop. The evaluator checks its SHA-256 against the grant, reconstructs every saved decision and compares the results. `run` considers `handover.resumed` and reuses a branch only when its entire step record matches. The saved and current fingerprints cover the corresponding pin, evidence and progress under the fixed Orders ingress v1 schema. They help reproduce a comparison. Anyone editing this exercise can recompute them.

The bars count conclusive checks, including violations. **Clear** covers only these ingress predicates. **Hold** means evidence, support or resources are missing. A confirmed violation takes precedence. Nothing establishes packet delivery or which server handled an earlier request.

Each step has 0–10 local budget units and 0–3,600 elapsed seconds. One unit evaluates a step. At 30 seconds the check times out. For missing or conflicting evidence, a stored source costs one more unit and a scoped file costs two. Each available request can distinguish pass from violation for one mandatory subject. Lower cost wins, then A, B and Guest in that order. There are no automatic requests or retries.

## Test the permission boundary

`access` models the grant and independent checks at open, resume and disclosure. A reader can view. The engineers can also run. The change owner can also approve and the custodian can also export to the review team. Each operation requires explicit rights, including view for this report. The actor may change at resume. Disclosure must keep that actor. Try removing one right or changing a group revision, policy version, issuer, selected step or audience at a single check.

The entire trusted time interval must fit within the grant, with an inclusive start and exclusive end. Both interval endpoints must stay continuous and nondecreasing. In the examples the start and last trusted time are 100 seconds, the end is 200 and the offline limit is 60 seconds. A latest possible time of 159 fits offline. At 160 it expires. Immediate revocation requires verified online checks. A known withdrawal blocks either mode. The clock is independent of the historical 10:00 evidence cut.

This local model follows Twin 3.3 §§13A, 27, 27A and 28B. It exercises one fixed group, case and procedure with fictional values. It supplies no live authentication, trusted clock, protected storage, durable shared service, network collection or release qualification.
