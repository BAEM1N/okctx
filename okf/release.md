---
type: "Playbook"
title: "Verify a release"
description: "Check the deployed version and service health before announcing a release."
tags: ["deploy", "release", "health"]
---

# Verify a release

## Check the version

Compare the running build ID with the release tag. If they differ, pause the rollout.

## Check service health

Compare the error rate with the pre-release baseline. Record the time window and the dashboard link.
