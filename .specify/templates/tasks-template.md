---
description: "Task list template for gpui-toolkit subsystem and feature implementation"
---

# Tasks: [FEATURE NAME]

* **Date:** [YYYY-MM-DD]
* **Version:** 0.1.0
* **Input:** Design documents from `/specs/[###-feature-name]/`
* **Prerequisites:** `plan.md` (required), `spec.md` (required), `research.md`, `data-model.md`, `contracts/`

## Format: `[ID] [P?] [Story] Description`

- **[P]:** Safe to execute in parallel (disjoint files and crates, no ordering dependency)
- **[Story]:** Scenario label from `spec.md` (`US1`, `US2`, `US3`)
- Every task names exact workspace paths (`crates/gpui-<name>/src/...`, `python-surface.toml`, `scripts/...`)

## Phase 1: Workspace and manifest setup

- [ ] T001 Verify Cargo manifest features, `publish` flags, and `#![forbid(unsafe_code)]` attributes in `crates/gpui-[name]/Cargo.toml` and `crates/gpui-[name]/src/lib.rs`
- [ ] T002 [P] Register module exports and error types in `crates/gpui-[name]/src/`

## Phase 2: Foundational types and contracts (blocking prerequisites)

- [ ] T003 Define core data structures, bounds checks, and traits from `contracts/` in `crates/gpui-[name]/src/`
- [ ] T004 [P] Add parser/input depth and allocation budget guards per `CONST-10` and `CONST-11`

## Phase 3: Scenario 1 - [Title] (Priority: P1)

- [ ] T005 [P] [US1] Write failing unit, property, or contract tests in `crates/gpui-[name]/tests/`
- [ ] T006 [US1] Implement P1 behavior in `crates/gpui-[name]/src/`
- [ ] T007 [P] [US1] Add `gpui-component-lab` story or headless verification case (if UI or visual surface)

## Phase 4: Scenario 2 - [Title] (Priority: P2)

- [ ] T008 [P] [US2] Write failing unit or integration tests in `crates/gpui-[name]/tests/`
- [ ] T009 [US2] Implement P2 behavior in `crates/gpui-[name]/src/`

## Phase 5: Parity, governance, and cross-platform verification

- [ ] T010 [P] Update `python-surface.toml` dispositions, CLI catalog/manifest entries, and `gpui-release-gates` metadata if public API or stability changed
- [ ] T011 [P] Update `AllocationBudget` assertions or Criterion benchmarks in `crates/gpui-[name]/benches/`
- [ ] T012 Run `cargo test -p gpui-[name]`, `just lint-host`, `just qa-scripts`, `just qa-api`, and `just wasm-check` (when WASM-reachable)
