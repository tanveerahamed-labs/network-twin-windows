# Scale input and report files

Keep each synthetic study and its report in a private working folder on the local C drive. Choose an existing folder outside saved cases and give each new file a fresh name ending in lowercase `.json`. Keep earlier versions so you can reproduce a comparison.

## Try a report comparison

1. Save an allowed synthetic example as `baseline.json` and export its report as `baseline-report.json`.
2. Reopen `baseline.json`, let the study run again and verify `baseline-report.json` against that review.
3. Try verification with a separate copy of the report containing one extra trailing space. The parsed JSON could describe the same result, yet the bytes differ. Keep the original file for the next comparison.

A match means that the file is byte-for-byte equal to the expected report supplied by the current review. It cannot establish who produced the file, confer a permission, certify a live system or turn modeled capacity into a measurement.

## What each operation checks

| Operation | Limit, inclusive | Meaning |
| --- | ---: | --- |
| Open input | 1,048,576 bytes | Reads the selected file unchanged. The study reader separately checks the input format and computes the result. |
| Save input or export report | 2,097,152 bytes | Creates a fresh file and checks the final bytes. An existing file stays in place, even if its content already matches. The smaller opening limit still applies to study inputs. |
| Verify report | 2,097,152 bytes each | Compares every byte of the selected report with the supplied expected bytes, including whitespace, line endings and any final newline. |

The byte operations use the same local file checks as Extend. They reject unpublished comparison drafts and protect recognized case folders, handovers and reserved database sidecar names from new output. On Windows, the writer checks a temporary file before publishing it without replacing a prior file. If a save acknowledgement is interrupted, inspect the destination before choosing another fresh name.

The file layer handles bytes. The caller must run the study reader and enforce the disclosure decision before offering save, export or verification. Keep private data out of these synthetic examples.
