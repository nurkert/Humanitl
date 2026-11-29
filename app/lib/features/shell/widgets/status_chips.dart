/// The chip row above a session: what it runs with, in the fields, order and
/// words of the terminal's status line (ADR-0026 point 2, #148).
///
/// One chip per field in the fixed order `holds`, `service`, `last_block`,
/// `isolation`, `folder`, `network`, `model`, `agent`, `changes`, each only
/// when the snapshot has something to say for it. `ui.status_fields`
/// removes chips and never reorders them; `holds` and `service` stay.
///
/// Every chip has a long and a short form after the words of the status
/// line (`daemon/bin/humanitl/src/status_text/line.rs`), and a glyph of its
/// category, so a short form still reads in context. The row starts with
/// all long forms and shortens chip by chip, least important first; only
/// when no chip can get shorter do fields go behind a chip "+N" in the drop
/// order, and `holds` and `service` never do. The tight form of `holds`
/// comes last of all. The hover label of every chip
/// carries its full text and where it leads.
///
/// Every value comes from the `Sessions` stream; the row decides nothing
/// about them (ADR-018). It only words them and opens, for each chip, the
/// place where its value is acted on. Navigation goes through the shell's
/// section switch (`NavIntent`) and the notes between features
/// (`flowRevealProvider`, `SettingsOpener`); no other feature's widget is
/// imported (ARCHITECTURE 5).
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ipc/config_providers.dart';
import '../../../core/ipc/connection.dart';
import '../../../core/ipc/flow_reveal.dart';
import '../../../core/shortcuts/intents.dart';
import '../../../core/shortcuts/shortcut_catalog.dart';
import '../../../core/time/now.dart';
import '../../../core/ui/announce.dart';
import '../../../core/ui/hover_label.dart';
import '../../../core/ui/settings_opener.dart';
import '../../../core/ui/shell_glyph.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../../sandbox/providers/disposable_review.dart';
import '../../sandbox/providers/sandbox_status_provider.dart';
import '../../settings/registry/setting_entry.dart' show SettingIds;
import '../providers/session_status.dart';
import '../section.dart';

/// Below this time left the countdown of `holds` takes the colour of its
/// state; the words stay the same.
const Duration statusChipDeadlineSoon = Duration(seconds: 30);

/// The widest a chip's text gets before it is shortened at the end; the
/// whole text stays in its hover label and its label for a screen reader.
/// The host of `last_block` is never cut: that chip has no cap.
const double statusChipMaxText = 440;

/// The edge of the state glyph before the text of a chip.
const double _glyph = 12;

/// How a chip is tinted. A tint only repeats what a word already says.
///
/// Ordered from weakest to strongest: "+N" takes the strongest tone of the
/// chips behind it.
enum StatusChipTone {
  /// No colour of its own.
  plain,

  /// A model server in the cloud.
  cloud,

  /// A decision deadline less than [statusChipDeadlineSoon] away.
  soon,

  /// A problem of the background service.
  problem,
}

/// The words of one chip.
@immutable
final class StatusChipData {
  /// Creates the words of [field].
  const StatusChipData({
    required this.field,
    required this.long,
    required this.short,
    required this.detail,
    required this.semanticsLabel,
    this.tight,
    this.semanticsValue,
    this.glyph,
    this.icon,
    this.tone = StatusChipTone.plain,
    this.whole = false,
  });

  /// Which field.
  final StatusField field;

  /// Its long form.
  final String long;

  /// Its short form, for a narrow row.
  final String short;

  /// An even tighter form, the last step before chips go behind "+N";
  /// only `holds` has one.
  final String? tight;

  /// Everything the field says, for the hover label.
  final String detail;

  /// The label for a screen reader; it does not change every second.
  final String semanticsLabel;

  /// What changes every second, read as the value: the time left.
  final String? semanticsValue;

  /// The state glyph before the text, if any.
  final HFlowState? glyph;

  /// The glyph of the field's category, before the text where no state
  /// glyph stands: so a short form reads in context.
  final ShellGlyph? icon;

  /// How it is tinted.
  final StatusChipTone tone;

  /// Whether the text is never cut at [statusChipMaxText].
  final bool whole;

  /// How many forms the chip has: long, short and maybe tight.
  int get forms => tight == null ? 2 : 3;

  /// The text at [level]: 0 long, 1 short, 2 tight.
  String text(int level) => switch (level) {
    0 => long,
    1 => short,
    _ => tight ?? short,
  };

  @override
  bool operator ==(Object other) =>
      other is StatusChipData &&
      other.field == field &&
      other.long == long &&
      other.short == short &&
      other.tight == tight &&
      other.detail == detail &&
      other.semanticsLabel == semanticsLabel &&
      other.semanticsValue == semanticsValue &&
      other.glyph == glyph &&
      other.icon == icon &&
      other.tone == tone &&
      other.whole == whole;

  @override
  int get hashCode => Object.hash(
    field,
    long,
    short,
    tight,
    detail,
    semanticsLabel,
    semanticsValue,
    glyph,
    icon,
    tone,
    whole,
  );
}

/// The chips of [shown] in the fixed order: the fields of [chosen], each
/// only when the snapshot has something to say for it.
///
/// [secondsLeft] is the time to the nearest deadline on the app's clock,
/// null without one. [daemon] is the background service as it last
/// reported; [live] says whether it still answers.
List<StatusChipData> statusChipData({
  required AppLocalizations l10n,
  required SessionStatus shown,
  required DaemonStatus? daemon,
  required bool live,
  required List<StatusField> chosen,
  int? secondsLeft,
}) => <StatusChipData>[
  for (final StatusField field in chosen)
    ?_chip(l10n, field, shown, daemon, live, secondsLeft),
];

StatusChipData? _chip(
  AppLocalizations l10n,
  StatusField field,
  SessionStatus status,
  DaemonStatus? daemon,
  bool live,
  int? secondsLeft,
) => switch (field) {
  StatusField.holds => _holds(l10n, status, daemon, secondsLeft),
  StatusField.service => _service(l10n, daemon, live),
  StatusField.lastBlock => _lastBlock(l10n, status.lastBlock),
  StatusField.isolation => _isolation(l10n, status.isolation),
  StatusField.folder => _folder(l10n, status.folder),
  StatusField.network => _network(l10n, status.network),
  StatusField.model => _model(l10n, status.modelServer),
  StatusField.agent => _agent(l10n, status.agent),
  StatusField.changes => _changes(l10n, status),
};

String _join(List<String> parts) => parts.join(' · ');

/// `m:ss`.
String _clock(int seconds) =>
    '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';

/// A chip whose long form is all it says.
StatusChipData _plain(
  StatusField field,
  String long,
  String short, {
  HFlowState? glyph,
  ShellGlyph? icon,
  StatusChipTone tone = StatusChipTone.plain,
  String? detail,
  bool whole = false,
}) => StatusChipData(
  field: field,
  long: long,
  short: short,
  detail: detail ?? long,
  semanticsLabel: detail ?? long,
  glyph: glyph,
  icon: icon,
  tone: tone,
  whole: whole,
);

StatusChipData? _holds(
  AppLocalizations l10n,
  SessionStatus status,
  DaemonStatus? daemon,
  int? secondsLeft,
) {
  final int count = status.holds.count;
  if (count == 0) {
    return null;
  }
  final int others = daemon == null ? 0 : math.max(0, daemon.holds - count);
  final String words = l10n.statusChipHolds(count);
  final String? clock = secondsLeft == null ? null : _clock(secondsLeft);
  final String othersText = others > 0
      ? l10n.statusChipHoldsOthers(others)
      : '';
  final String long = _join(<String>[
    words,
    ?clock,
    if (othersText.isNotEmpty) othersText,
  ]);
  return StatusChipData(
    field: StatusField.holds,
    long: long,
    short: _join(<String>[l10n.statusChipHoldsShort(count), ?clock]),
    tight: _join(<String>['$count', ?clock]),
    detail: long,
    // Die Zahl und die anderen Sessions im Namen, die Restzeit im Wert: So
    // liest ein Screenreader den Namen nicht jede Sekunde neu.
    semanticsLabel: _join(<String>[
      words,
      if (othersText.isNotEmpty) othersText,
    ]),
    semanticsValue: clock,
    glyph: HFlowState.held,
    tone: secondsLeft != null && secondsLeft < statusChipDeadlineSoon.inSeconds
        ? StatusChipTone.soon
        : StatusChipTone.plain,
  );
}

StatusChipData? _service(
  AppLocalizations l10n,
  DaemonStatus? daemon,
  bool live,
) {
  final (String, String)? text = switch ((live, daemon)) {
    (false, _) => (
      l10n.statusChipServiceUnreachable,
      l10n.statusChipServiceShortUnreachable,
    ),
    (true, null) => null,
    (true, final DaemonStatus daemon) when daemon.problems.isNotEmpty => (
      l10n.statusChipServiceProblems(daemon.problems.length),
      l10n.statusChipServiceShortProblems(daemon.problems.length),
    ),
    (true, final DaemonStatus daemon)
        when daemon.state == ServiceState.degraded =>
      (l10n.statusChipServiceDegraded, l10n.statusChipServiceShortDegraded),
    _ => null,
  };
  return text == null
      ? null
      : _plain(
          StatusField.service,
          text.$1,
          text.$2,
          glyph: HFlowState.error,
          tone: StatusChipTone.problem,
        );
}

StatusChipData? _lastBlock(AppLocalizations l10n, LastBlock? block) {
  if (block == null) {
    return null;
  }
  final WhyOutcome? outcome = block.outcome;
  final String host = block.host.isEmpty
      ? l10n.statusChipBlockedRequest
      : block.host;
  final bool refused = outcome?.refused ?? false;
  final String head = refused
      ? l10n.statusChipBlocked(host)
      : l10n.statusChipFailed(host);
  // Der Host wird nie gekürzt; nur der Ausgang wird kürzer.
  return _plain(
    StatusField.lastBlock,
    _join(<String>[head, _outcome(l10n, outcome)]),
    _join(<String>[head, _outcomeShort(l10n, outcome)]),
    glyph: refused ? HFlowState.blocked : HFlowState.error,
    whole: true,
  );
}

String _outcome(
  AppLocalizations l10n,
  WhyOutcome? outcome,
) => switch (outcome) {
  null => l10n.statusChipOutcomeUnknown,
  WhyOutcome.delivered => l10n.statusChipOutcomeDelivered,
  WhyOutcome.destinationAnsweredError => l10n.statusChipOutcomeDestinationError,
  WhyOutcome.blockedByPerson => l10n.statusChipOutcomeBlockedByPerson,
  WhyOutcome.blockedByRule => l10n.statusChipOutcomeBlockedByRule,
  WhyOutcome.blockedByNetworkMode => l10n.statusChipOutcomeNetworkMode,
  WhyOutcome.deadlinePassed => l10n.statusChipOutcomeDeadlinePassed,
  WhyOutcome.secretBlocked => l10n.statusChipOutcomeSecret,
  WhyOutcome.limit => l10n.statusChipOutcomeLimit,
  WhyOutcome.authorityMismatch => l10n.statusChipOutcomeAuthorityMismatch,
  WhyOutcome.clientTlsRefused => l10n.statusChipOutcomeClientTlsRefused,
  WhyOutcome.clientGaveUp => l10n.statusChipOutcomeClientGaveUp,
  WhyOutcome.privateAddress => l10n.statusChipOutcomePrivateAddress,
  WhyOutcome.dnsFailed => l10n.statusChipOutcomeDnsFailed,
  WhyOutcome.connectFailed => l10n.statusChipOutcomeConnectFailed,
  WhyOutcome.upstreamTimeout => l10n.statusChipOutcomeUpstreamTimeout,
  WhyOutcome.upstreamTlsFailed => l10n.statusChipOutcomeUpstreamTls,
  WhyOutcome.decisionProxyClosed => l10n.statusChipOutcomeDecisionProxyClosed,
  WhyOutcome.noRoute => l10n.statusChipOutcomeNoRoute,
};

String _outcomeShort(
  AppLocalizations l10n,
  WhyOutcome? outcome,
) => switch (outcome) {
  null => l10n.statusChipOutcomeShortUnknown,
  WhyOutcome.delivered => l10n.statusChipOutcomeShortDelivered,
  WhyOutcome.destinationAnsweredError =>
    l10n.statusChipOutcomeShortDestinationError,
  WhyOutcome.blockedByPerson => l10n.statusChipOutcomeShortBlockedByPerson,
  WhyOutcome.blockedByRule => l10n.statusChipOutcomeShortBlockedByRule,
  WhyOutcome.blockedByNetworkMode => l10n.statusChipOutcomeShortNetworkMode,
  WhyOutcome.deadlinePassed => l10n.statusChipOutcomeShortDeadlinePassed,
  WhyOutcome.secretBlocked => l10n.statusChipOutcomeShortSecret,
  WhyOutcome.limit => l10n.statusChipOutcomeShortLimit,
  WhyOutcome.authorityMismatch => l10n.statusChipOutcomeShortAuthorityMismatch,
  WhyOutcome.clientTlsRefused => l10n.statusChipOutcomeShortClientTlsRefused,
  WhyOutcome.clientGaveUp => l10n.statusChipOutcomeShortClientGaveUp,
  WhyOutcome.privateAddress => l10n.statusChipOutcomeShortPrivateAddress,
  WhyOutcome.dnsFailed => l10n.statusChipOutcomeShortDnsFailed,
  WhyOutcome.connectFailed => l10n.statusChipOutcomeShortConnectFailed,
  WhyOutcome.upstreamTimeout => l10n.statusChipOutcomeShortUpstreamTimeout,
  WhyOutcome.upstreamTlsFailed => l10n.statusChipOutcomeShortUpstreamTls,
  WhyOutcome.decisionProxyClosed =>
    l10n.statusChipOutcomeShortDecisionProxyClosed,
  WhyOutcome.noRoute => l10n.statusChipOutcomeShortNoRoute,
};

/// The level only; the sandbox backend and the minimum stand in the hover
/// label, and "below the minimum" in the chip only when the floor is not
/// met.
StatusChipData? _isolation(AppLocalizations l10n, IsolationStatus? isolation) {
  if (isolation == null) {
    return null;
  }
  final String long = switch (isolation.level) {
    IsolationLevel.policy => l10n.statusChipIsolationPolicy,
    IsolationLevel.namespaces => l10n.statusChipIsolationNamespaces,
    IsolationLevel.kernel => l10n.statusChipIsolationKernel,
    null => l10n.statusChipIsolationUnknown,
  };
  final String short = switch (isolation.level) {
    IsolationLevel.policy => l10n.statusChipIsolationShortPolicy,
    IsolationLevel.namespaces => l10n.statusChipIsolationShortNamespaces,
    IsolationLevel.kernel => l10n.statusChipIsolationShortKernel,
    null => l10n.statusChipIsolationShortUnknown,
  };
  final String? below = isolation.floorMet ? null : l10n.statusChipBelowMinimum;
  return _plain(
    StatusField.isolation,
    _join(<String>[long, ?below]),
    _join(<String>[short, ?below]),
    icon: ShellGlyph.isolation,
    detail: _join(<String>[
      long,
      if (isolation.backend.isNotEmpty) isolation.backend,
      below ?? l10n.statusChipMinimumMet,
    ]),
  );
}

StatusChipData? _folder(AppLocalizations l10n, FolderStatus? folder) {
  if (folder == null) {
    return null;
  }
  return _plain(
    StatusField.folder,
    switch (folder.mode) {
      FolderMode.workingCopy => l10n.statusChipFolderWorkingCopy,
      FolderMode.direct => l10n.statusChipFolderDirect,
      FolderMode.readOnly => l10n.statusChipFolderReadOnly,
      null => l10n.statusChipFolderUnknown,
    },
    switch (folder.mode) {
      FolderMode.workingCopy => l10n.statusChipFolderShortWorkingCopy,
      FolderMode.direct => l10n.statusChipFolderDirect,
      FolderMode.readOnly => l10n.statusChipFolderReadOnly,
      null => l10n.statusChipFolderShortUnknown,
    },
    icon: ShellGlyph.folder,
  );
}

StatusChipData? _network(AppLocalizations l10n, NetworkStatus? network) {
  if (network == null) {
    return null;
  }
  // Unter Block wird nicht gefragt; eine Pause des Fragens ändert dort
  // nichts (`status_text.rs`, `network`).
  final bool paused = network.paused && network.mode != NetworkMode.block;
  final String long = _join(<String>[
    switch (network.mode) {
      NetworkMode.ask => l10n.statusChipNetworkAsk,
      NetworkMode.block => l10n.statusChipNetworkBlock,
      NetworkMode.decisionProxy => l10n.statusChipNetworkDecisionProxy,
      null => l10n.statusChipNetworkUnknown,
    },
    if (network.mode == NetworkMode.ask && network.askWhere.isEmpty)
      l10n.statusChipNetworkNobodyAsked,
    if (paused) l10n.statusChipNetworkPaused,
  ]);
  final String short = switch ((network.mode, paused)) {
    (NetworkMode.ask, false) => l10n.statusChipNetworkAsk,
    (NetworkMode.ask, true) => l10n.statusChipNetworkShortAskPaused,
    (NetworkMode.block, _) => l10n.statusChipNetworkBlock,
    (NetworkMode.decisionProxy, false) => l10n.statusChipNetworkDecisionProxy,
    (NetworkMode.decisionProxy, true) => l10n.statusChipNetworkShortProxyPaused,
    (null, _) => l10n.statusChipNetworkShortUnknown,
  };
  return _plain(StatusField.network, long, short, icon: ShellGlyph.globe);
}

String _level(AppLocalizations l10n, SettingLevel? level, String mark) {
  final String name = switch (level) {
    SettingLevel.defaultLevel => l10n.statusChipLevelDefault,
    SettingLevel.mine => l10n.statusChipLevelMine,
    SettingLevel.thisProject => l10n.statusChipLevelThisProject,
    SettingLevel.thisSession => l10n.statusChipLevelThisSession,
    SettingLevel.company => l10n.statusChipLevelCompany,
    null => '',
  };
  return <String>[name, mark].where((String s) => s.isNotEmpty).join(', ');
}

StatusChipData? _model(AppLocalizations l10n, ModelServerStatus? model) {
  if (model == null || model.name.isEmpty) {
    return null;
  }
  final String level = _level(l10n, model.level, model.mark);
  final Diagnostic? problem = model.problem;
  // Das Wort für den Ort steht immer da, auch ohne Antwort: Ein unbekannter
  // Ort ist „noch nicht geprüft", nie lokal.
  final String reach = switch (model.reach) {
    Reach.local => l10n.statusChipReachLocal,
    Reach.lan => l10n.statusChipReachLan,
    Reach.cloud => l10n.statusChipReachCloud,
    Reach.unknown || null => l10n.statusChipReachUnknown,
  };
  return _plain(
    StatusField.model,
    _join(<String>[
      model.name,
      if (level.isNotEmpty) level,
      reach,
      if (problem != null) l10n.statusChipModelProblem(problem.code),
    ]),
    _join(<String>[model.name, reach]),
    icon: ShellGlyph.cpu,
    tone: model.reach == Reach.cloud
        ? StatusChipTone.cloud
        : StatusChipTone.plain,
  );
}

StatusChipData? _agent(AppLocalizations l10n, AgentStatus? agent) {
  if (agent == null) {
    return null;
  }
  return _plain(
    StatusField.agent,
    _join(<String>[
      <String>[agent.id, agent.version].where((s) => s.isNotEmpty).join(' '),
      switch (agent.source) {
        AgentOrigin.depot => l10n.statusChipAgentDepot,
        AgentOrigin.host => l10n.statusChipAgentHost,
        null => l10n.statusChipAgentUnknown,
      },
    ]),
    agent.id,
    icon: ShellGlyph.bot,
  );
}

String _age(AppLocalizations l10n, Duration age) {
  final int seconds = math.max(0, age.inSeconds);
  return switch (seconds) {
    < 60 => l10n.statusChipAgeSeconds(seconds),
    < 3600 => l10n.statusChipAgeMinutes(seconds ~/ 60),
    _ => l10n.statusChipAgeHours(seconds ~/ 3600),
  };
}

/// "14 changes · 2 h", short "14 changes": the layers that counted
/// something, summed, with the age of the oldest.
StatusChipData? _changes(AppLocalizations l10n, SessionStatus status) {
  final List<PendingChanges> counted = <PendingChanges>[
    for (final PendingChanges layer in status.changes)
      if (!layer.notCounted && (layer.count > 0 || layer.truncated)) layer,
  ];
  if (counted.isEmpty) {
    return null;
  }
  final int count = counted.fold(
    0,
    (int sum, PendingChanges l) => sum + l.count,
  );
  final bool more = counted.any((PendingChanges l) => l.truncated);
  final List<DateTime> since = <DateTime>[
    for (final PendingChanges layer in counted) ?layer.since,
  ]..sort();
  final DateTime? server = status.serverTime;
  final String words = more
      ? l10n.statusChipChangesMore(count)
      : l10n.statusChipChanges(count);
  return _plain(
    StatusField.changes,
    _join(<String>[
      words,
      if (since.isNotEmpty && server != null)
        _age(l10n, server.difference(since.first)),
    ]),
    words,
    icon: ShellGlyph.fileDiff,
  );
}

/// Which chips stand, in which form, and which go behind "+N".
@immutable
final class StatusChipFit {
  /// Creates the split.
  const StatusChipFit({
    required this.shown,
    required this.hidden,
    required this.levels,
    this.fits = true,
  });

  /// The chips that stand, in the fixed order.
  final List<StatusField> shown;

  /// The chips behind "+N", in the fixed order.
  final List<StatusField> hidden;

  /// The form of each chip that stands: 0 long, 1 short, 2 tight.
  final Map<StatusField, int> levels;

  /// Whether the row fits; false only when not even `holds` and `service`
  /// fit in their tightest form.
  final bool fits;

  /// The form [field] stands in.
  int levelOf(StatusField field) => levels[field] ?? 0;
}

/// The order in which chips take their short form, least important first:
/// the drop order, then `service`, then `holds`.
const List<StatusField> statusChipShortenOrder = <StatusField>[
  ...StatusField.dropOrder,
  StatusField.service,
  StatusField.holds,
];

/// Splits [fields] for [available] pixels, chip by chip: from all long
/// forms, while the row is wider, the next chip in [statusChipShortenOrder]
/// takes its short form; only when no chip can get shorter do fields go
/// behind "+N" in [StatusField.dropOrder], and `holds` and `service` never
/// do. The tight form of `holds` is the very last resort, when `holds` and
/// `service` alone do not fit.
///
/// [width] is the width of a field's chip at a level (0 long, 1 short,
/// 2 tight), [forms] how many levels it has, [more] the width of "+N" for N
/// hidden chips, [gap] the space between two chips.
StatusChipFit fitStatusChips({
  required List<StatusField> fields,
  required double available,
  required double Function(StatusField field, int level) width,
  required int Function(StatusField field) forms,
  required double Function(int hidden) more,
  required double gap,
}) {
  final Map<StatusField, int> levels = <StatusField, int>{
    for (final StatusField field in fields) field: 0,
  };
  final List<StatusField> shown = List<StatusField>.of(fields);
  final List<StatusField> hidden = <StatusField>[];
  bool fits() {
    double sum = 0;
    for (final StatusField field in shown) {
      sum += width(field, levels[field]!);
    }
    if (hidden.isNotEmpty) {
      sum += more(hidden.length);
    }
    final int chips = shown.length + (hidden.isEmpty ? 0 : 1);
    return sum + gap * math.max(0, chips - 1) <= available;
  }

  void shorten(int level) {
    for (final StatusField field in statusChipShortenOrder) {
      if (fits()) {
        break;
      }
      if (levels.containsKey(field) && forms(field) > level) {
        levels[field] = level;
      }
    }
  }

  shorten(1);
  for (final StatusField drop in StatusField.dropOrder) {
    if (fits()) {
      break;
    }
    if (shown.remove(drop)) {
      hidden.add(drop);
      levels.remove(drop);
    }
  }
  // Die engste Form von `holds` ("2 · 0:42") ist der letzte Ausweg: erst
  // wenn `holds` und `service` allein nicht mehr passen. „2 waiting · 0:42"
  // ist wichtiger als `agent` und `changes`.
  shorten(2);
  return StatusChipFit(
    shown: shown,
    hidden: <StatusField>[
      for (final StatusField field in fields)
        if (hidden.contains(field)) field,
    ],
    levels: levels,
    fits: fits(),
  );
}

/// The row of chips above the session view.
///
/// Draws nothing without a session in the view's project or against a
/// background service that does not answer `Sessions`.
class StatusChipRow extends ConsumerStatefulWidget {
  /// Creates the row.
  const StatusChipRow({super.key});

  @override
  ConsumerState<StatusChipRow> createState() => _StatusChipRowState();
}

class _StatusChipRowState extends ConsumerState<StatusChipRow> {
  final GlobalKey _moreAnchor = GlobalKey(debugLabel: 'status-chip-more');
  OverlayEntry? _menu;

  /// The time left when the connection broke: the row's clock stands still
  /// then, as the one of the Decisions view does (`FrozenSections`).
  int? _frozenSecondsLeft;

  @override
  void initState() {
    super.initState();
    ref.listenManual<ShownSession?>(shownSessionProvider, _sessionChanged);
    ref.listenManual<DaemonStatus?>(
      sessionStatusProvider.select((SessionsBoard board) => board.daemon),
      _daemonChanged,
    );
  }

  @override
  void dispose() {
    _closeMore();
    super.dispose();
  }

  /// A change of `holds` politely, a passed deadline assertively and once;
  /// the countdown never (ADR-0026 point 2).
  void _sessionChanged(ShownSession? previous, ShownSession? next) {
    if (!mounted || previous == null || next == null) {
      return;
    }
    final SessionStatus before = previous.status;
    final SessionStatus now = next.status;
    if (before.sessionId != now.sessionId) {
      return;
    }
    final AppLocalizations l10n = context.l10n;
    if (now.expiries.count > before.expiries.count) {
      announceAssertively(context, l10n.statusChipDeadlinePassed);
      return;
    }
    if (now.holds.count != before.holds.count) {
      announcePolitely(
        context,
        now.holds.count == 0
            ? l10n.statusChipHoldsNone
            : l10n.statusChipHolds(now.holds.count),
      );
    }
  }

  /// A new problem of the background service, politely. The first report
  /// is no change: the chip says it, and the row is read as it comes.
  void _daemonChanged(DaemonStatus? previous, DaemonStatus? next) {
    if (!mounted ||
        previous == null ||
        next == null ||
        ref.read(shownSessionProvider) == null) {
      return;
    }
    final bool worse =
        next.problems.length > previous.problems.length ||
        (next.state == ServiceState.degraded &&
            previous.state != ServiceState.degraded);
    if (!worse) {
      return;
    }
    final StatusChipData? chip = _service(context.l10n, next, true);
    if (chip != null) {
      announcePolitely(context, chip.long);
    }
  }

  void _go(Section section) =>
      Actions.maybeInvoke<NavIntent>(context, NavIntent(section.index));

  /// Opens the place where the value of [field] is acted on.
  void _open(StatusField field, SessionStatus status) {
    switch (field) {
      case StatusField.holds:
        _go(Section.intercept);
      case StatusField.service:
        // Die Prüfung des Rechners (`humanitl doctor`) steht unter
        // Einrichten.
        _go(Section.setup);
      case StatusField.lastBlock:
        // Bis das „Warum?" kommt (1.6b), der Verlauf mit genau diesem Fluss.
        final String flow = status.lastBlock?.flowId ?? '';
        if (flow.isEmpty) {
          _go(Section.history);
        } else {
          ref.read(flowRevealProvider.notifier).request(FlowId(flow));
        }
      case StatusField.isolation:
        ref.read(sandboxTabChoiceProvider.notifier).go(SandboxTab.isolation);
        _go(Section.sandbox);
      case StatusField.folder || StatusField.network || StatusField.model:
        // Die Einstellungen der Session stehen bis Punkt 2.5 auf der Seite
        // der Sandbox.
        _go(Section.sandbox);
      case StatusField.agent:
        SettingsOpener.maybeOf(context)?.open(SettingIds.agentsDepot);
      case StatusField.changes:
        ref.read(disposableReviewProvider.notifier).show();
        _go(Section.sandbox);
    }
  }

  void _closeMore() {
    _menu?.remove();
    _menu = null;
  }

  /// Opens the menu of the chips behind "+N" under it; it takes the
  /// keyboard and gives it back when it closes (`HLayerScope`).
  void _openMore(List<StatusChipData> hidden, SessionStatus status) {
    final RenderObject? anchor = _moreAnchor.currentContext?.findRenderObject();
    final OverlayState? overlay = Overlay.maybeOf(context);
    if (anchor is! RenderBox || !anchor.hasSize || overlay == null) {
      return;
    }
    _closeMore();
    HLayerScope.claimKeyboard();
    final RenderObject? space = overlay.context.findRenderObject();
    final Offset global = anchor.localToGlobal(Offset(0, anchor.size.height));
    final Offset at = space is RenderBox && space.hasSize
        ? space.globalToLocal(global)
        : global;
    final HTokens tokens = HTheme.of(context);
    final String label = context.l10n.statusChipMoreLabel(hidden.length);
    final OverlayEntry entry = OverlayEntry(
      builder: (BuildContext context) => HTheme(
        tokens: tokens,
        child: _MoreMenu(
          at: at,
          items: hidden,
          semanticsLabel: label,
          onDismiss: _closeMore,
          onPick: (StatusField field) {
            _closeMore();
            _open(field, status);
          },
        ),
      ),
    );
    _menu = entry;
    overlay.insert(entry);
  }

  @override
  Widget build(BuildContext context) {
    final ShownSession? shown = ref.watch(shownSessionProvider);
    if (shown == null) {
      return const SizedBox.shrink();
    }
    final DaemonStatus? daemon = ref.watch(
      sessionStatusProvider.select((SessionsBoard board) => board.daemon),
    );
    final bool live = ref.watch(linkLiveProvider);
    final List<String>? names = ref.watch(
      configProvider.select(
        (AsyncValue<ConfigValues> config) => config.value?.uiStatusFields,
      ),
    );
    final DateTime? deadline = shown.status.holds.count > 0
        ? shown.nearestDeadline
        : null;
    // Eine Sekunde, nicht vier Bilder je Sekunde: Nur der Countdown hängt
    // an der Uhr, und nur, solange eine Anfrage wartet. Ohne Verbindung
    // steht die Uhr still wie die der Entscheidungen; was dann gezeigt wird,
    // ist ein Schnappschuss.
    int? secondsLeft;
    if (deadline == null) {
      _frozenSecondsLeft = null;
    } else if (live || _frozenSecondsLeft == null) {
      secondsLeft = ref.watch(
        nowProvider.select(
          (DateTime now) => math.max(0, deadline.difference(now).inSeconds),
        ),
      );
      _frozenSecondsLeft = secondsLeft;
    } else {
      secondsLeft = _frozenSecondsLeft;
    }
    final AppLocalizations l10n = context.l10n;
    final HTokens tokens = HTheme.of(context);
    final List<StatusChipData> chips = statusChipData(
      l10n: l10n,
      shown: shown.status,
      daemon: daemon,
      live: live,
      chosen: StatusField.chosen(names),
      secondsLeft: secondsLeft,
    );
    if (chips.isEmpty) {
      // `ui.status_fields` ohne Felder und nichts, was wartet oder klemmt:
      // keine leere Leiste.
      return const SizedBox.shrink();
    }
    final double gap = tokens.spacing.x2;
    return Semantics(
      container: true,
      label: l10n.statusChipRowLabel,
      child: DecoratedBox(
        key: const Key('status-chip-row'),
        decoration: BoxDecoration(
          color: tokens.colors.bg1,
          border: Border(bottom: BorderSide(color: tokens.colors.line)),
        ),
        // So hoch wie die Kopfleiste, die Linie darin; bei größerer Schrift
        // wächst sie mit den Chips.
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: tokens.sizes.headerBar),
          child: Padding(
            // Der Chip hält 2 px für seinen Fokusring frei; so steht seine
            // Kante auf der Linie des Programmzeichens in der Kopfleiste.
            padding: EdgeInsets.symmetric(
              horizontal: tokens.spacing.x3 - _ring,
            ),
            child: LayoutBuilder(
              builder: (BuildContext context, BoxConstraints room) {
                final Map<StatusField, StatusChipData> byField =
                    <StatusField, StatusChipData>{
                      for (final StatusChipData chip in chips) chip.field: chip,
                    };
                final StatusChipFit fit = fitStatusChips(
                  fields: <StatusField>[
                    for (final StatusChipData chip in chips) chip.field,
                  ],
                  available: room.maxWidth,
                  width: (StatusField field, int level) =>
                      statusChipWidth(context, byField[field]!, level: level),
                  forms: (StatusField field) => byField[field]!.forms,
                  more: (int hidden) =>
                      _moreWidth(context, l10n.statusChipMore(hidden)),
                  gap: gap,
                );
                final List<StatusChipData> hidden = <StatusChipData>[
                  for (final StatusField field in fit.hidden) byField[field]!,
                ];
                StatusChip chip(StatusField field) => StatusChip(
                  data: byField[field]!,
                  level: fit.levelOf(field),
                  onPressed: () => _open(field, shown.status),
                );
                return Row(
                  children: <Widget>[
                    for (final StatusField field in fit.shown) ...<Widget>[
                      if (field != fit.shown.first) SizedBox(width: gap),
                      // `holds` und `service` gehen nie hinter „+N"; reicht
                      // die Breite nicht einmal für sie, kürzen sie ihren
                      // Text, statt über den Rand zu laufen. Nur dann: Ein
                      // `Flexible` bekäme sonst nur seinen Anteil des Rests
                      // und kürzte, was Platz hätte.
                      if (field.alwaysShown && !fit.fits)
                        Flexible(child: chip(field))
                      else
                        chip(field),
                    ],
                    if (hidden.isNotEmpty) ...<Widget>[
                      SizedBox(width: gap),
                      _MoreChip(
                        key: _moreAnchor,
                        hidden: hidden,
                        onPressed: () => _openMore(hidden, shown.status),
                      ),
                    ],
                  ],
                );
              },
            ),
          ),
        ),
      ),
    );
  }
}

/// The room `HControl` keeps around a button for its focus ring, on each
/// side (`HFocusRingMetrics.width`, which `humanitl_ui` does not export).
/// The test `chip widths are measured exactly` holds it to the drawn width.
const double _ring = 2;

/// What a button adds around its label: the padding and the ring room on
/// both sides.
final double _chrome = 2 * HButtonSize.sm.padding + 2 * _ring;

/// The colour of [tone]'s surface and hairline, null for [StatusChipTone.plain].
Color? _toneColor(HTokens tokens, StatusChipTone tone) => switch (tone) {
  StatusChipTone.plain => null,
  StatusChipTone.problem => tokens.stateColor(HFlowState.error),
  StatusChipTone.cloud => tokens.colors.warning,
  StatusChipTone.soon => tokens.stateColor(HFlowState.held),
};

/// The text style of a chip in [tone].
TextStyle _textStyle(HTokens tokens, StatusChipTone tone) => tokens
    .typography
    .ui12
    .copyWith(fontFeatures: const <FontFeature>[FontFeature.tabularFigures()])
    .tinted(switch (tone) {
      StatusChipTone.plain => tokens.colors.fg0,
      StatusChipTone.problem => tokens.stateTextColor(HFlowState.error),
      StatusChipTone.cloud => tokens.colors.warningText,
      StatusChipTone.soon => tokens.stateTextColor(HFlowState.held),
    });

double _textWidth(BuildContext context, String text, TextStyle style) {
  final TextPainter painter = TextPainter(
    text: TextSpan(
      text: text,
      style: DefaultTextStyle.of(context).style.merge(style),
    ),
    textDirection: Directionality.of(context),
    textScaler: MediaQuery.textScalerOf(context),
    maxLines: 1,
  )..layout();
  final double width = painter.width;
  painter.dispose();
  return width;
}

double _moreWidth(BuildContext context, String text) =>
    _textWidth(
      context,
      text,
      _textStyle(HTheme.of(context), StatusChipTone.plain),
    ).ceilToDouble() +
    _chrome;

/// The width the chip of [data] takes in [context] in the short or the
/// long form: its text (up to [statusChipMaxText] unless it is kept whole),
/// the glyph and the chrome of the button.
double statusChipWidth(
  BuildContext context,
  StatusChipData data, {
  required int level,
}) {
  final double natural = _textWidth(
    context,
    data.text(level),
    _textStyle(HTheme.of(context), data.tone),
  );
  final double text = data.whole
      ? natural
      : math.min(natural, statusChipMaxText);
  return text.ceilToDouble() +
      _chrome +
      (data.glyph == null && data.icon == null ? 0 : _glyph + HSpace.x2);
}

/// The glyph before the text of [data]: its state, else its category.
Widget? _leading(StatusChipData data, Color color) {
  final HFlowState? glyph = data.glyph;
  final ShellGlyph? icon = data.icon;
  if (glyph != null) {
    return ExcludeSemantics(
      child: HStateGlyph(state: glyph, size: _glyph),
    );
  }
  if (icon != null) {
    return ExcludeSemantics(
      child: ShellGlyphIcon(icon, size: _glyph, color: color),
    );
  }
  return null;
}

/// Where a chip leads, for its hover label.
String statusChipDestination(AppLocalizations l10n, StatusField field) =>
    switch (field) {
      StatusField.holds => l10n.statusChipOpenDecisions,
      StatusField.service => l10n.statusChipOpenSetup,
      StatusField.lastBlock => l10n.statusChipOpenHistory,
      StatusField.isolation => l10n.statusChipOpenIsolation,
      StatusField.folder ||
      StatusField.network ||
      StatusField.model => l10n.statusChipOpenSandbox,
      StatusField.agent => l10n.statusChipOpenAgents,
      StatusField.changes => l10n.statusChipOpenChanges,
    };

/// The hover label of a chip: its full text, and where it leads.
String statusChipHover(AppLocalizations l10n, StatusChipData data) =>
    '${data.detail}\n${statusChipDestination(l10n, data.field)}';

/// A button in the frame of a chip: neutral as a quiet secondary button, in
/// a tone on a ten-percent tint of its state colour with a hairline in the
/// colour's text variant, as an `HBadge` stands.
class _ChipFrame extends StatelessWidget {
  const _ChipFrame({
    required this.tone,
    required this.onPressed,
    required this.child,
    this.buttonKey,
    this.leading,
    this.semanticsLabel,
  });

  final StatusChipTone tone;
  final VoidCallback onPressed;
  final Widget child;
  final Key? buttonKey;
  final Widget? leading;
  final String? semanticsLabel;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Color? color = _toneColor(tokens, tone);
    final HButton button = HButton(
      key: buttonKey,
      variant: color == null ? HButtonVariant.secondary : HButtonVariant.ghost,
      semanticsLabel: semanticsLabel,
      onPressed: onPressed,
      leading: leading,
      child: child,
    );
    if (color == null) {
      return button;
    }
    return Stack(
      children: <Widget>[
        Positioned.fill(
          child: Padding(
            padding: const EdgeInsets.all(_ring),
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: HColorDerivation.tint(color),
                borderRadius: BorderRadius.circular(tokens.radii.control),
                border: Border.all(color: tokens.stateTextOf(color)),
              ),
            ),
          ),
        ),
        button,
      ],
    );
  }
}

/// One chip: a quiet button with the long or the short form of its field.
class StatusChip extends StatelessWidget {
  /// Creates the chip of [data].
  const StatusChip({
    required this.data,
    required this.onPressed,
    this.level = 0,
    super.key,
  });

  /// What it says.
  final StatusChipData data;

  /// Its form: 0 long, 1 short, 2 tight.
  final int level;

  /// Opens the place of its value.
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final TextStyle style = _textStyle(tokens, data.tone);
    final Widget text = ExcludeSemantics(
      child: Text(
        data.text(level),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        softWrap: false,
        style: style,
      ),
    );
    return HoverLabel(
      label: statusChipHover(context.l10n, data),
      side: HoverLabelSide.below,
      child: Semantics(
        value: data.semanticsValue,
        child: _ChipFrame(
          buttonKey: Key('status-chip-${data.field.key}'),
          tone: data.tone,
          semanticsLabel: data.semanticsLabel,
          onPressed: onPressed,
          leading: _leading(
            data,
            data.tone == StatusChipTone.plain
                ? tokens.colors.fg1
                : style.color!,
          ),
          child: data.whole
              ? text
              : ConstrainedBox(
                  constraints: const BoxConstraints(
                    maxWidth: statusChipMaxText,
                  ),
                  child: text,
                ),
        ),
      ),
    );
  }
}

/// The chip "+N": in the strongest tone of the chips behind it.
class _MoreChip extends StatelessWidget {
  const _MoreChip({required this.hidden, required this.onPressed, super.key});

  final List<StatusChipData> hidden;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final AppLocalizations l10n = context.l10n;
    final StatusChipTone tone = hidden
        .map((StatusChipData chip) => chip.tone)
        .reduce(
          (StatusChipTone a, StatusChipTone b) => a.index >= b.index ? a : b,
        );
    return HoverLabel(
      label: l10n.statusChipMoreLabel(hidden.length),
      side: HoverLabelSide.below,
      child: _ChipFrame(
        buttonKey: const Key('status-chip-more-button'),
        tone: tone,
        semanticsLabel: l10n.statusChipMoreLabel(hidden.length),
        onPressed: onPressed,
        child: ExcludeSemantics(
          child: Text(
            l10n.statusChipMore(hidden.length),
            key: const Key('status-chip-more'),
            maxLines: 1,
            style: _textStyle(HTheme.of(context), tone),
          ),
        ),
      ),
    );
  }
}

/// The menu of the chips behind "+N": each entry with the glyph and tone of
/// its chip, focusable, in the fixed order.
///
/// It takes the keyboard when it opens (the first entry), the arrow keys and
/// `Tab` move between the entries, `Enter` and `Space` open one, `Esc` and a
/// click beside it close it; closing gives the keyboard back
/// (`HLayerScope`).
class _MoreMenu extends StatefulWidget {
  const _MoreMenu({
    required this.at,
    required this.items,
    required this.semanticsLabel,
    required this.onDismiss,
    required this.onPick,
  });

  final Offset at;
  final List<StatusChipData> items;
  final String semanticsLabel;
  final VoidCallback onDismiss;
  final void Function(StatusField field) onPick;

  /// The width of the text of an entry.
  static const double textWidth = 260;

  @override
  State<_MoreMenu> createState() => _MoreMenuState();
}

class _MoreMenuState extends State<_MoreMenu> {
  final FocusNode _first = FocusNode(debugLabel: 'status-chip-menu-first');

  @override
  void initState() {
    super.initState();
    // Nach dem Bild, in dem die Ebene ihren Bereich fokussiert: dann der
    // erste Eintrag darin.
    WidgetsBinding.instance.addPostFrameCallback((Duration _) {
      if (mounted) {
        _first.requestFocus();
      }
    });
  }

  @override
  void dispose() {
    _first.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Size window = MediaQuery.sizeOf(context);
    final double width =
        _MoreMenu.textWidth + _glyph + HSpace.x2 + _chrome + 2 * HSpace.x1;
    final double left = widget.at.dx.clamp(
      0.0,
      math.max(0.0, window.width - width - HSpace.x2),
    );
    return Stack(
      children: <Widget>[
        Positioned.fill(
          child: GestureDetector(
            behavior: HitTestBehavior.translucent,
            onTap: widget.onDismiss,
            onSecondaryTap: widget.onDismiss,
            child: const SizedBox.expand(),
          ),
        ),
        Positioned(
          left: left,
          top: widget.at.dy + HSpace.x1,
          child: CallbackShortcuts(
            // Die Tasten aus dem Katalog: `Esc` schließt die Ebene, die Pfeile
            // gehen durch die Liste (HUM-420).
            bindings: AppShortcut.bind<VoidCallback>(
              <AppShortcut, VoidCallback>{
                AppShortcut.closeLayer: widget.onDismiss,
                AppShortcut.listNext: () =>
                    FocusManager.instance.primaryFocus?.nextFocus(),
                AppShortcut.listPrevious: () =>
                    FocusManager.instance.primaryFocus?.previousFocus(),
              },
            ),
            child: HLayerScope(
              child: FocusTraversalGroup(
                child: Semantics(
                  container: true,
                  label: widget.semanticsLabel,
                  child: Container(
                    key: const Key('status-chip-menu'),
                    width: width,
                    padding: const EdgeInsets.all(HSpace.x1),
                    decoration: BoxDecoration(
                      color: tokens.colors.bg2,
                      border: Border.all(color: tokens.colors.line),
                      borderRadius: BorderRadius.circular(tokens.radii.card),
                    ),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        for (final StatusChipData item in widget.items)
                          HButton(
                            key: Key('status-chip-menu-${item.field.key}'),
                            variant: HButtonVariant.ghost,
                            focusNode: item == widget.items.first
                                ? _first
                                : null,
                            semanticsLabel: item.semanticsLabel,
                            onPressed: () => widget.onPick(item.field),
                            leading: SizedBox.square(
                              dimension: _glyph,
                              child: _leading(
                                item,
                                item.tone == StatusChipTone.plain
                                    ? tokens.colors.fg1
                                    : _textStyle(tokens, item.tone).color!,
                              ),
                            ),
                            child: SizedBox(
                              width: _MoreMenu.textWidth,
                              child: ExcludeSemantics(
                                child: Text(
                                  item.long,
                                  style: _textStyle(tokens, item.tone),
                                ),
                              ),
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}
