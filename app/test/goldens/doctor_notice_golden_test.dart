// Golden der Doctor-Liste mit Hinweisen (GitHub #289), in den vier Varianten
// aus `support/golden_variants.dart`: die Lage aus #265, Claude Code gewählt
// und nicht angemeldet, OpenCode von niemandem gewählt. Zwei `ok`-Zeilen
// tragen einen Hinweis und stehen leise da, grüne Marke, kein Knopf, der Titel
// in Grau und dahinter „Details"; die eine Warnung behält ihren Knopf.
//
// Erneuern mit `make goldens-update`.

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/client_providers.dart';
import 'package:humanitl/core/ipc/fake_daemon_client.dart';
import 'package:humanitl/features/setup/widgets/doctor_list.dart';

import 'support/golden_variants.dart';

const List<DoctorCheck> _lines = <DoctorCheck>[
  DoctorCheck(
    id: DoctorCheckId.rules,
    status: DoctorStatus.ok,
    evidence: '12 rules read from rules.yaml',
  ),
  DoctorCheck(
    id: 'agent-depot-claude',
    status: DoctorStatus.warn,
    evidence: 'Claude Code 2.1.3 installed in isolation, not logged in',
    diagnostic: Diagnostic(
      code: 'AGENT_009',
      severity: Severity.warning,
      why: 'Claude Code is installed in isolation and holds no stored login',
      fix: FixAction.copyCommand(command: 'humanitl agents login claude'),
    ),
  ),
  DoctorCheck(
    id: 'agent-depot-opencode',
    status: DoctorStatus.ok,
    evidence:
        'OpenCode 1.0.4 installed in isolation, not logged in; '
        'not chosen, so nothing to do',
    diagnostic: Diagnostic(
      code: 'AGENT_009',
      severity: Severity.info,
      why: 'OpenCode is installed in isolation and holds no stored login',
      fix: FixAction.copyCommand(command: 'humanitl agents login opencode'),
    ),
  ),
  DoctorCheck(
    id: DoctorCheckId.agentInstall,
    status: DoctorStatus.ok,
    evidence: 'npm missing for installing OpenCode in isolation',
    diagnostic: Diagnostic(
      code: 'AGENT_021',
      severity: Severity.info,
      why:
          'installing OpenCode in isolation needs programs of this computer '
          'that are missing: npm; no sandbox was started',
      fix: FixAction.copyCommand(command: 'sudo apt install npm'),
    ),
  ),
];

void main() {
  // Ein Aufruf mit dem Namen als Literal: `golden_variants_complete_test`
  // liest die Namen aus dem Quelltext.
  goldenVariants(
    'setup_doctor_notice',
    constraints: const BoxConstraints.tightFor(width: 720, height: 340),
    builder: (GoldenVariant variant) => goldenFrame(
      variant: variant,
      padding: const EdgeInsets.all(16),
      overrides: <Override>[
        daemonClientProvider.overrideWithValue(FakeDaemonClient.empty()),
      ],
      child: const Align(
        alignment: Alignment.topLeft,
        child: DoctorList(checks: _lines),
      ),
    ),
  );
}
