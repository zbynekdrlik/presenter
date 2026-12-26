# Architecture Decision Records

This directory contains Architecture Decision Records (ADRs) documenting significant technical decisions.

## Lifecycle States

- **Proposed**: Under discussion, not yet implemented
- **Accepted**: Approved and implemented
- **Deprecated**: Superseded by newer decision
- **Rejected**: Considered but not adopted

## ADR Index

| Number | Title | Status | Date |
|---|---|---|---|
| [0001](0001-architecture-stack.md) | Backend stack | Accepted | 2025-09-27 |
| [0002](0002-bible-sources.md) | Bible sources | Accepted | 2025-09-27 |
| [0004](0004-resolume-settings-and-integration.md) | Resolume settings and integration | Accepted | 2025-09-30 |
| [0005](0005-persistence-repository-modularization.md) | Repository split by feature | Accepted | 2025-10-10 |
| [0006](0006-slide-metadata-and-bible-canonical-metadata.md) | Slide metadata and canonical Bible metadata | Accepted | 2025-10-11 |
| [0007](0007-stage-heartbeat.md) | Stage display heartbeat | Accepted | 2025-10-01 |
| [0008](0008-ndi-true-latency.md) | True NDI latency from server to display | Accepted | 2026-07-01 |
| [0009](0009-stream-graphics.md) | Stream graphics | Accepted | 2026-08-20 |

## Creating New ADRs

1. Copy `template.md` to `NNNN-<slug>.md` (use next available number)
2. Fill in all sections
3. Set status to "Proposed"
4. Link from PR description
5. Update this index
6. Change status to "Accepted" when implemented

## Template

See [template.md](template.md) for the standard ADR format.
