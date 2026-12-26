# Network Twin · S2 Local R2

**Windows x64 development build 0.3.0-local.2**  
Explore a fictional Orders service using deterministic, local Rust evaluators. No account, paid service, network equipment or lab is required. This build is unsigned and has no deployment or change authority.

## Start an investigation

Extract the Windows archive into a fresh folder on C: and keep its files together. Open **NetworkTwin.exe**. The prepared Windows computer supplies the local reader environment. S1 Evidence remains available in the sidebar.

1. Open **Flow forecast** and choose **Baseline**. Select B and examine the returned SYN-ACK. With the ordinary fresh connection, B cannot establish the database session or send the request.
2. Select **Narrow**. Both prescribed exchanges can complete while the guest rule and X isolation still hold. **Broad** lets X reach the protected interface. That violates a mandatory obligation even when both backend exchanges succeed.
3. In **Compare policies**, follow the changed controls. Warehouse requires A and B in the same assignment. If A needs a condition that B excludes, each path can be individually possible but Warehouse is Block. Independent or aligned unknowns can leave Warehouse on Hold. A failed isolation rule can block the mandatory total while Warehouse is Clear. **Restore policy** shows how restoring the exact configuration can bring back the original failure.
4. In **Translation path**, compare **Exchange** with **Second generation**. Follow the forward and reverse steps of the selected connection. One matching binding cannot establish another binding's generation.
5. In **Decision strategy**, switch from **Hidden** to **Observed**. The chooser must use the same action for every state it cannot distinguish at decision time. A signal arriving after the choice is too late.
6. In **Service delivery**, compare forced split, independent selections and a failed branch. Review each selected path alongside the peak load on each physical supply. Check whether the requirement includes both branches even when the selector never chooses one.

### Check an observation after the forecast

Select **Flow forecast → Narrow** and use **Save review** to write to a new directory on C:. A saved review includes the original synthetic input, the computed answer and checksums. **Reopen** recomputes the result. An incomplete computation has no completed digest or review export.

Use **Sample observations** and select **Linked operation** to save a fictional set of linked observations for this exercise. The menu also has separate samples for **Two identity issuers** and **Payload identity**. Open it with **Check observations**. The historical handler, measured dispatch and client receipt, journal transaction and exactly-once finding have their own evidence. One linked attempt can be resolved while the other network trials are still unobserved. No approval follows.

Use **Blank observation form** to start with no admitted evidence. Each record needs a matching time, scope, identity, session, trial, phase and location. A stage allowance alone cannot establish terminal delivery. The reader excludes a wrong branch and withholds incompatible reports for a single sample. A missing event in an incomplete capture supplies no observed denial.

### Follow an unresolved conclusion

- In **Flow forecast**, compare **Independent stages** and **Linked stages**. Both start with uncertain translation and an uncertain path for X. The first permits four combinations. The second requires the stages to vary together. Select an alternative to see exactly where each trajectory ends. A missing record without an explicit finite domain remains open.
- In **Connection reuse**, select **Dispatch unbridged**. The narrower dispatch interval retains the possible and continuously eligible members. Their presence does not identify the handler. **Dispatch window** adds the bridge and **Dispatch conflict** shows contrary evidence.
- **Wrong account** distinguishes a confirmed violation from whether another matching commit exists. **Payload match**, **Payload mismatch** and **Payload conflict** test declared synthetic identifiers across accepted attempts and journal receipts. A response or repeated operation key cannot prove payload identity.
- When independent registries name an endpoint, the historical handler can be resolved locally while the cross-study link remains open. The two-issuer exercise includes a time-qualified mapping and witness. Removing the mapping preserves the local identity and withholds the cross-study result.

**Open limited** loads only a supported synthetic projection. The history receipt contains only the permitted timeout statement. The allocation receipt withholds the joint ledger. Synthetic authority declarations exercise the evaluator and confer no real permission.

## Choose the question before reading the result

| View | CLI study | What it establishes |
|---|---|---|
| Flow forecast | `flow` | Fresh frontend, backend and database transport, a specific guest denial and X isolation |
| Translation path | `direct` | Direct packet pair or complete exchange, ordered policies, inverse bindings, peer ownership and endpoint identity |
| Compare policies | `compare` | Paired outcomes per subject, first effective difference and changed prerequisites |
| Restore policy | `restore` | Three named revisions, normalized configuration equality and modeled network behavior |
| Decision strategy | `worlds` | Fixed action, robustness, existence, exclusive attempt or a strategy limited to visible signals |
| Orders incident | `incident` | Forecast and historical investigation with distinct evidence commitments |
| Request timeline | `history` | Time-qualified eligibility, dispatch, identity, transport evidence and knowledge cuts |
| Connection reuse | `service` | Attempt and stream linkage, local and backend cache origins, journal coverage and fulfillment |
| Joint capacity | `capacity` | Simultaneous loads, selector correlations, release times, reservations, aliases and guarantees |
| Service delivery | `cohort` | The actual selection rule, each selected network path, both protection requirements and one shared resource ledger |
| Work order | `order` | Results retained in canonical order when computation ends early |

**Clear** means the stated property holds across the admitted alternatives of that question. **Block** means a required property fails under its decision rule. **Hold** means the evidence or coverage cannot support a definitive answer. In an agreement check these terms describe whether a measurement supports the forecast. A correctly predicted failure can agree with a measurement.

**Possible** answers an existence question. The same choice need not work in every state. Inspect the explicit query mode and witnesses. A feasibility example does not grant capacity, establish delivery or approve an operation.

## Reproduce from PowerShell

Run these commands from the extracted package. Choose fresh output names on C:. Use a new directory for each saved forecast.

```powershell
.\twin.exe explain direct --list --json
.\twin.exe explain direct --case paired-exchange --json
.\twin.exe explain flow --case unplaced --workers 16 --delay-first --json
.\twin.exe explain flow --case phase-deny --only b
.\twin.exe explain compare --case translation-gap
.\twin.exe explain restore --case baseline
.\twin.exe explain worlds --case hidden
.\twin.exe explain history --case scoped-selection --json
.\twin.exe explain service --case backend-cache --json
.\twin.exe explain capacity --case possible-vector --json
.\twin.exe explain cohort --case correlated --json
.\twin.exe explain order --case good-first --budget 1 --workers 4 --delay-first
```

To modify an input, export a public example, edit a separate copy and reload it. Native rule order uses chain and order fields. Keep the order of selector coordinates and ordered stages.

```powershell
.\twin.exe explain flow --case separate-sockets --emit input.json
.\twin.exe explain flow --input input.json --json
.\twin.exe explain flow --case narrow --save forecast --json
.\twin.exe explain reopen --forecast forecast --json
.\twin.exe explain assess --forecast forecast --emit blank.json --detailed
.\twin.exe explain assess --forecast forecast --emit operation.json --linked-example
.\twin.exe explain assess --forecast forecast --input operation.json --json
```

A different forecast, a changed digest or a partial prediction cannot receive credit for the sample operation. The sample is synthetic test data. No production statement or independently witnessed business outcome is implied.

You can export further synthetic questions and measurement forms after saving the full narrow flow.

```powershell
.\twin.exe explain flow --case independent-stages --json
.\twin.exe explain service --case dispatch-unbridged --json
.\twin.exe explain service --case payload-mismatch --json
.\twin.exe explain assess --forecast forecast --emit authorities.json --dual-issuer-example
.\twin.exe explain assess --forecast forecast --input authorities.json --json
.\twin.exe explain assess --forecast forecast --emit payload.json --payload-example
.\twin.exe explain assess --forecast forecast --input payload.json --json
```

## Boundaries

Use synthetic data only. This build reads a defined JSON vocabulary, evaluates bounded alternatives and produces local records. It does not contact devices, modify a network or infer that modeled configuration is installed. Imported labels of authority, observation origin and coverage are assumptions. Matching checksums establish byte consistency only.

R2 accepts the supported earlier question shapes. Recompute an older exercise from its input when moving between builds. Reopen verifies the result format and bytes, so keep the previous executable for previous saved reviews. Use the engineering notes to check limits, field semantics, and reproducibility.
