# Frust - Testing Guide

## Purpose

This document is the canonical testing policy and runbook for Frust. It
defines which behavior each test tier owns, which gates are required for a
change, how visual baselines are produced, and how the headless Linux GPU host
is used. Build, run, release, and dependency-pin instructions remain in
`docs/DEVELOPMENT.md`; benchmark fairness and measurement rules remain in
`benchmarks/PROTOCOL.md`.

Frust has three materially different rendering environments. They must not be
collapsed into a single golden-image suite:

1. **CPU/headless:** deterministic framework and raster coverage without a
   display or GPU.
2. **Native GPU/headless:** Frust scene -> `frust-engine` -> wgpu -> Vulkan texture ->
   readback, with no X server, window, surface, or swapchain.
3. **Platform end-to-end:** Android/iOS owns the window, compositor, lifecycle,
   input, accessibility, fonts, density, and system UI. Screenshots from this
   tier have their own platform baselines.

The test strategy is defense in depth: inexpensive semantic tests explain most
failures; pixel tests catch visual regressions; platform tests catch integration
behavior that an offscreen texture cannot model; physical devices remain the
authority for hardware-specific behavior.

The guide is an index plus topic files in `docs/testing/`; each opens with its purpose, owning crates
and a "Read when" line. Read only the one your task touches.

## Test Tiers

The T0-T8 tier table, the host-dependent skip rule and the Windows host run:

- [tiers-and-host-tests.md](testing/tiers-and-host-tests.md) — tier table, host-dependent tests, Windows x64 host. Read when choosing a tier or skipping on a missing host facility.
- [tester-driver.md](testing/tester-driver.md) — `frust::testing::Tester`, rig migration, route reads. Every frame it paints is checked with `validate_frame_plan` (device-free: compile and scheduler at fixed capabilities, default page config, empty retained store), so a test fails on a frame the scheduler would refuse unless `TesterOptions::allow_refused_frames` is set. Read when writing a T1 interaction test.

## Current Coverage

Test inventory by area, source-scan gates, and the known gaps (CI scope):

- [coverage-framework-and-gates.md](testing/coverage-framework-and-gates.md) — framework, conformance gates, tooling and plugin tests, known gaps. Read when finding the test that covers an area.
- [coverage-render-and-goldens.md](testing/coverage-render-and-goldens.md) — render path, GPU smoke, golden corpus, gallery. Read when adding a render or golden test.

## Required Host Gate

- [host-gate.md](testing/host-gate.md) — the verify chain and feature-gated or platform-gated commands. Read when finishing a change.

## Native Headless GPU Rendering

- [native-headless-gpu.md](testing/native-headless-gpu.md) — why X is not required, preflight, adapter pin, GPU run metadata. Read when running or debugging a T3 GPU test.

## Golden Image Policy

Sections Golden Classes, Deterministic Inputs, Comparison and Baseline Updates:

- [golden-classes.md](testing/golden-classes.md) — golden classes and how CPU and engine output are held together. Read when adding a class or widening a tolerance.
- [golden-inputs-and-updates.md](testing/golden-inputs-and-updates.md) — deterministic inputs, comparison, baseline updates. Read when writing a golden case or promoting a baseline.

## Coverage Catalog

- [golden-inputs-and-updates.md](testing/golden-inputs-and-updates.md) — the visual case catalog. Read when choosing which visual states to cover.

## Android Emulator GPU Lab

- [android-emulator-lab.md](testing/android-emulator-lab.md) — AVD setup, start without X, capture, the smoke entry point, scenario matrix. Read when running the T5 emulator tier.

## Xorg, Xvfb, and VirtualGL Fallback

- [android-emulator-lab.md](testing/android-emulator-lab.md) — the escalation order when `-gpu host` needs an X server. Read when host-GPU emulator faults.

## Desktop, iOS, and Physical Devices

- [platform-and-tooling.md](testing/platform-and-tooling.md) — manual desktop, iOS Simulator and physical-device checks. Read when a change reaches a window or a device.

## Tooling, Plugins, and Packaging

- [platform-and-tooling.md](testing/platform-and-tooling.md) — which layer tests the CLI, drive, TUI, templates, plugins and FFI. Read when touching tooling or a plugin backend.

## Performance, Coverage, and Robustness

- [gates-and-triage.md](testing/gates-and-triage.md) — benchmarks versus goldens, scheduled robustness work, flaky-test rule. Read when planning non-functional gates.

## Gate Selection

- [gates-and-triage.md](testing/gates-and-triage.md) — the change-area to extra-gate table. Read when deciding what to run beyond the host gate.

## Failure Triage

- [gates-and-triage.md](testing/gates-and-triage.md) — classifying a rendering failure before touching a baseline. Read when a golden or emulator run fails.

## Headless Runner Operations

- [native-headless-gpu.md](testing/native-headless-gpu.md) — the GPU runner account, pinned versions, cleanup. Read when operating the GPU runner.
