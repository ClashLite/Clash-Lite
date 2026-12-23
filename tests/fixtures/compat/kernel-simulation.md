# Kernel validation boundary

No Concord executable is bundled in this module checkout. The kernel helper only executes an executable whose SHA-256 appears in `scripts/concord.lock`; synthetic stand-ins are rejected before any spawn. Output parsing is unit-tested with simulated JSON only. This fixture directory does not claim a real kernel acceptance.
