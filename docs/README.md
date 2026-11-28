# Documentation

Applies to: Humanitl 0.1

Where to find what. Pages marked *generated* come from the code through `cargo xtask docs`; CI
fails when they are stale.

## Using Humanitl

| Page | What it answers |
|---|---|
| [`guides/install.md`](guides/install.md) | prerequisites, `.deb`, AppImage, the user service, checks, removal |
| [`guides/getting-started.md`](guides/getting-started.md) | from the terminal: `humanitl go claude`, the first-start screen, the prefix key, keeping a session running in the background, opening it again in the app, clean up |
| [`guides/first-session.md`](guides/first-session.md) | from the setup screen to the first request that waits for a decision, a rule and the audit check |
| [`guides/agent-profiles.md`](guides/agent-profiles.md) | profiles, the OpenCode adapter, writing an adapter, phone-home hosts |
| [`guides/agent-depot.md`](guides/agent-depot.md) | agents installed in isolation: when to install in isolation, Claude Code installed in isolation step by step, what it protects and what not, the company lock, current limits |
| [`guides/verify-download.md`](guides/verify-download.md) | checking a download against `SHA256SUMS`, and what that proves |
| [`guides/decision-proxy-mitmproxy.md`](guides/decision-proxy-mitmproxy.md) | mitmproxy behind Humanitl: the two CAs, `egress.proxy`, ask mode `upstream`, deciding in mitmproxy |
| [`guides/decision-proxy-burp.md`](guides/decision-proxy-burp.md) | Burp Suite behind Humanitl, tried by the AI with Burp Community 2026.11.2 under Xvfb: the settings file Burp needs, exporting the CA, holding and deciding in Burp, what the agent sees on Drop, why `proxy_resolve = proxy`, what is open for the owner |

## Reference

| Page | What it answers |
|---|---|
| [`reference/rules.md`](reference/rules.md) | every rule field, matching semantics, evaluation order, recipes, bundled rules |
| [`reference/cli.md`](reference/cli.md) | every command and flag (*generated*) |
| [`CONFIG.md`](CONFIG.md) | every configuration key with type, default, tier and project scope (*generated*, German) |
| [`DIAGNOSTICS.md`](DIAGNOSTICS.md) | every diagnostic code with trigger and fix (*generated*, German) |
| [`reference/limits.md`](reference/limits.md) | the resource limits and `stream: true` |
| [`reference/parity.md`](reference/parity.md) | which RPC each CLI command and screen uses (*generated*) |
| [`cli.md`](cli.md) | what `humanitl run`, `doctor`, `config`, `audit` and `daemon` do step by step |
| [`PROTOCOL.md`](PROTOCOL.md) | the gRPC contract |
| [`GLOSSARY.md`](GLOSSARY.md) | terms in German and English |

## Security

| Page | What it answers |
|---|---|
| [`SECURITY.md`](SECURITY.md) | the claim, the three guarantees, side channels, proxy, rules, audit, reporting |
| [`THREAT-MODEL.md`](THREAT-MODEL.md) | assets, attackers, trust boundaries, attack surface, residual risks |

## Building Humanitl

| Page | What it answers |
|---|---|
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | layers, crates and the dependency rules CI enforces |
| [`DESIGN.md`](DESIGN.md) | the "Airlock" design system: tokens, components, motion |
| [`UX.md`](UX.md) | screens and flows |
| [`UX-BASELINE.md`](UX-BASELINE.md) | the present state before sprint 9: every setting with its levels and surfaces, every command and screen, the twelve workflows with step counts, defaults that are not sealed, gaps (German) |
| [`INSTALL.md`](INSTALL.md) | maintainer notes: APT repository, unit hardening, packaging, test matrix |
| [`guides/release-process.md`](guides/release-process.md) | cutting a release with `tools/release.sh`, the changelog, what to do on red |
| [`guides/maintaining.md`](guides/maintaining.md) | issue forms, labels as code, landing through a pull request with auto-merge, the repository settings behind it |
| [`adr/README.md`](adr/README.md) | architecture decision records |
| [`design/tools-on-request.md`](design/tools-on-request.md) | design behind ADR-0029: tools for the agent on request, off by default; catalog format, request path, sealing rules, card, contract and threat table (not built yet) |
