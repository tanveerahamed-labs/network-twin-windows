# Network Twin Windows qualification

Private, manual validation for the four `repair/S1` through `repair/S4` branches. The default branch contains only the checks. Source commits stay unchanged.

Use only the standard GitHub-hosted Windows x64 image. Keep the organization’s zero-dollar overage block enabled. Recheck remaining included usage before each dispatch. Run one stage at a time. The initial readiness check has a five-minute ceiling. Each stage uses a two-job matrix. The normal ceiling is 30 minutes per job. The native job checks the Windows-only roster and strict lint. The package job checks the complete integrated roster and the ordinary, capture and repeat builds. Both jobs must pass on the same revision. A missing result, timeout, failure, changed revision or skipped required test holds that stage. Repeated attempts require a new decision.

For a separate cold build after a recorded timeout, the matching stage and recovery input allow up to 45 minutes per job. For S3 select `S3-51520149399` to repeat the [timed-out run](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51520149399). The default is `normal`. There is no automatic retry. The recovery run repeats both jobs from scratch on the same source with the same verification steps and test expectations. Keep each timed-out attempt visible.

Use only synthetic samples. Never import private grade keys, authentic customer material or application credentials. Store no build caches or binary artifacts on GitHub. Use the recorded commit, machine details, test names, outcomes and package identities to evaluate each run.

Windows Server results can establish native behavior on the tested VM. Separate offline desktop, accessibility, field performance and independent acceptance checks remain necessary. Nothing here approves a merge or release.
