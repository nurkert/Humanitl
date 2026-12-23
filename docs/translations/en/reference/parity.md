---
source: reference/parity.md
source-sha256: 34bf9397e1fcb7567b15dc3b9d25191a7b5e482abf9c5e6e83e33ac80e9ce868
lang: en
---
# Parity table

Applies to: Humanitl 0.1

<!-- Erzeugt von `cargo xtask docs` (HUM-078). Nicht von Hand ändern. -->

Every capability is an RPC first; command line and interface are thin
clients of the same proto (ADR-018). The table puts every method of the
service next to its subcommand and its place in the interface.

Sources:

- RPC: the service methods under `proto/humanitl/v1/`;
- CLI: `PARITY` in `daemon/bin/humanitl/src/parity.rs`;
- UI: `parity` in `app/lib/core/parity.dart`, path below `app/lib/`;
- Exemptions: `daemon/xtask/parity_exempt.toml`.

An RPC without a CLI row and without an exemption breaks the CI job
`parity-check`; an RPC without a place in the interface is a warning.

| RPC | CLI | UI |
|---|---|---|
| `Humanitl.Agents` | `humanitl agents cancel`<br>`humanitl agents install`<br>`humanitl agents remove`<br>`humanitl agents source`<br>`humanitl agents status`<br>`humanitl agents update`<br>`humanitl go`<br>`humanitl setup` | `features/settings/categories/agents_category` |
| `Humanitl.Audit` | `humanitl audit export`<br>`humanitl audit verify` | `features/audit/audit_screen` |
| `Humanitl.Decide` | `humanitl flows decide` | `features/intercept/widgets/action_bar` |
| `Humanitl.DiscoverLlm` | `humanitl llm discover` | `features/setup/widgets/llm_discover_sheet` |
| `Humanitl.Doctor` | `humanitl doctor` | `features/setup/widgets/doctor_list` |
| `Humanitl.Egress` | `humanitl egress auth remove`<br>`humanitl egress auth set`<br>`humanitl egress check`<br>`humanitl egress status` | missing |
| `Humanitl.Exec` | `humanitl sandbox exec` | `features/sandbox/widgets/terminal_tabs` |
| `Humanitl.GetBody` | `humanitl flows show --body` | `features/history/history_detail` |
| `Humanitl.GetConfig` | `humanitl config catalog`<br>`humanitl config catalog --project`<br>`humanitl settings`<br>`humanitl settings --project`<br>`humanitl setup` | `features/settings/settings_panel` |
| `Humanitl.GetFlow` | `humanitl flows show` | `features/history/history_detail` |
| `Humanitl.GetInfo` | `humanitl daemon status` | `features/shell/connection_gate` |
| `Humanitl.GetSessionSummary` | `humanitl sessions summary` | missing |
| `Humanitl.Intercept` | `humanitl intercept pause`<br>`humanitl intercept resume`<br>`humanitl intercept status` | `features/shell/widgets/intercept_pill` |
| `Humanitl.ListFlows` | `humanitl flows list` | `features/history/history_screen` |
| `Humanitl.LlmKey` | `humanitl go`<br>`humanitl llm key remove`<br>`humanitl llm key set`<br>`humanitl llm key status`<br>`humanitl setup` | `features/settings/widgets/servers/server_detail` |
| `Humanitl.LlmServers` | `humanitl llm server add`<br>`humanitl llm server assign`<br>`humanitl llm server confirm`<br>`humanitl llm server edit`<br>`humanitl llm server ls`<br>`humanitl llm server rename`<br>`humanitl llm server rm`<br>`humanitl llm server unassign`<br>`humanitl llm server use` | `features/settings/categories/models_category` |
| `Humanitl.Onboarding` | `humanitl go`<br>`humanitl setup`<br>`humanitl setup --again`<br>`humanitl setup --skip` | missing |
| `Humanitl.ProbeLlm` | `humanitl llm test` | `features/setup/widgets/llm_check` |
| `Humanitl.Projects` | `humanitl app`<br>`humanitl go`<br>`humanitl projects clean`<br>`humanitl projects forget`<br>`humanitl projects ls`<br>`humanitl projects proposal`<br>`humanitl projects show`<br>`humanitl settings --project` | missing |
| `Humanitl.Rules` | `humanitl rules add`<br>`humanitl rules disable`<br>`humanitl rules dry-run`<br>`humanitl rules enable`<br>`humanitl rules list`<br>`humanitl rules reload`<br>`humanitl rules remove`<br>`humanitl rules reorder`<br>`humanitl rules test`<br>`humanitl rules update` | `features/rules/rules_screen` |
| `Humanitl.Sandbox` | `humanitl go`<br>`humanitl go --dir`<br>`humanitl go --disposable`<br>`humanitl go --kernel`<br>`humanitl go --ro`<br>`humanitl go --rw`<br>`humanitl run`<br>`humanitl run --direct`<br>`humanitl run --disposable`<br>`humanitl sandbox apply`<br>`humanitl sandbox changes`<br>`humanitl sandbox discard`<br>`humanitl sandbox plan` | `features/sandbox/sandbox_screen` |
| `Humanitl.SandboxBackends` | `humanitl sandbox backends` | missing |
| `Humanitl.Sessions` | `humanitl sessions`<br>`humanitl sessions watch` | `features/shell/widgets/status_chips` |
| `Humanitl.SetConfig` | `humanitl settings`<br>`humanitl setup` | `core/ui/fix_control` |
| `Humanitl.Subscribe` | `humanitl run --ask terminal` | `features/intercept/widgets/queue_pane` |
| `Humanitl.Terminal` | `humanitl sandbox attach`<br>`humanitl sandbox attach --shell` | `features/sandbox/widgets/terminal_pane` |
| `Humanitl.Update` | `humanitl update apply`<br>`humanitl update check` | `features/shell/widgets/update_notice` |

## UI gaps

- `Humanitl.Egress`
- `Humanitl.GetSessionSummary`
- `Humanitl.Onboarding`
- `Humanitl.Projects`
- `Humanitl.SandboxBackends`

## Exemptions

None. Every RPC has a subcommand.
