# Backend (Headless Core) Development Guidelines

> Headless core (`crates/mosaic-core`) and build/packaging script conventions for Mosaic.

---

## Overview

Mosaic is a pure-Rust Cargo workspace with no external server or browser runtime. In this repository, "backend" refers to the headless domain crate (`crates/mosaic-core`) and companion release/dependency scripts (`scripts/`).

Conventions marked "Established" reflect shipped code in the workspace. Update a guideline in the same turn whenever a durable contract changes.

---

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | `mosaic-core` module layout, export naming, and PDFium staging | Established |
| [Database Guidelines](./database-guidelines.md) | Versioned JSON settings persistence and bounded in-memory caches | Established |
| [Error Handling](./error-handling.md) | Typed domain errors, partial-failure counts, and cancellation | Established |
| [Logging Guidelines](./logging-guidelines.md) | `log`/`env_logger` host logging levels and privacy rules | Established |
| [Quality Guidelines](./quality-guidelines.md) | Cargo/just CI gates, 24 MP benchmarks, and Windows packaging | Established |

---

**Language**: All documentation should be written in **English**.
