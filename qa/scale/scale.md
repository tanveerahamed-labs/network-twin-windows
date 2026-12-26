# S5 Scale workspace

Start in **Publication & recovery** with the lost-acknowledgment example. Look at the visible commit positions, then select the finding that explains the retry. Inspect the referenced input field and its preview. Use **All values** to compare exact numbers before and after the retry. This exercises the evaluator on an invented history. For a durable local exercise, use the separate **Live session** view.

## Work through a case

1. Choose a study on the left and a profile above the result. The first example loads in memory. **Open input** accepts a complete S5 synthetic JSON document through the local reader on C:. No device or network operation is involved.
2. Read the grade, explanation and next step together. Clear means that this model met its predicate. Hold marks an unresolved condition. Block marks a failed condition. A grade never grants access or establishes a measured workload capacity.
3. Select a bar to inspect its label, exact value and supplied grade. Bars share a zero baseline and a scale within this study. A dark dash marks a nonzero target. A zero ceiling for missed requests is binding. The intake byte series alone has no target. The study defines whether a goal is a floor or a ceiling. **All values** opens the full table. Studies without points show counts by grade.
4. Select a highlighted metric to open the full metric list. Find a reason by title, ID, explanation or field pointer. Grade filters narrow the findings list only. **Evidence** shows the selected reason, its input-relative JSON pointers and previews supplied by the reviewer. Expand **Field SHA-256** for the associated digest. A shortened preview is only an excerpt. **Record** shows available review and input digests.
5. **Edit profile** opens a separate draft. Change a value and select **Review changes**. The entire document is evaluated in memory. Large documents use adjacent UTF-8 parts without added separators. Select all and undo apply to the current part. **Reset text** restores the whole starting document. **Cancel edit** discards the draft. **Revert** restores the review from before the last successful edit.
6. **Save input** writes the admitted input bytes. **Export report** writes the report derived from that review. Both actions require a new local JSON name on C:. **Verify report** compares the selected file byte for byte against the generated report. This verifies exact equality only. It does not authenticate the author, source or external system.

For a second exercise, open the procedure study and compare the profiles with missing and restored policy B. Look for the change in the step-specific finding and the corresponding supplied input fields. Then choose the revoked profile. The workspace should show only the public refusal and navigation to another input. It discards the draft, previous review, input controls, history and report options for that result.

## Keyboard

| Keys | Action |
| --- | --- |
| Ctrl+1 through Ctrl+9 | Starting example in rail order |
| Ctrl+Shift+L | Open the Live session panel |
| Ctrl+Shift+4 | Return to S4 Extend |
| Ctrl+O and Ctrl+S | Open and save synthetic input |
| Ctrl+E and Ctrl+Enter | Edit profile and review the draft |
| Ctrl+F | Focus finding search |
| F3 and Shift+F3 | Next and previous matching finding |
| Ctrl+M | View all metrics |
| Tab, Shift+Tab, Enter and Space | Move focus and activate a control |

Finish or cancel a draft before changing studies. A refused file open removes the prior answer. A malformed draft stays visibly unreviewed so the author can correct it. The desktop never displays parser diagnostics containing raw user values. File operations and evaluation run one at a time off the rendering thread.

## Integration and validation

The desktop crate routes this workspace through `scale.rs` and the modules in `scale/`. The parent application supplies `crate::paint`, `crate::menus::choose` and `crate::picker`. It must call `Workspace::guard_close` when S5 is hidden so a pending room write still receives close protection. Rendering S5 calls the guard internally. The UI's `ready()` signal reports a renderable study, public refusal or room. It conveys no acceptance or qualification. When a close request shares a frame with a click, the close takes priority. Navigation also takes priority over a simultaneous session action.

The tests in `scale/tests.rs` send pointer and keyboard events into actual egui passes. They cover 1030×690 and 1440×900 layouts, findings, chart and record controls, invalid drafts, changed inputs, one-step restoration, refusal and undo isolation, single-job admission, navigation and all nine shortcuts. Supplementary tests check UTF-8 chunk boundaries and chart scaling. Tests use the in-process evaluator without a paired worker or a native file dialog. File-system qualification and service trials are independent checks.
