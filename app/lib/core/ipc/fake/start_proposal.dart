/// `Projects(proposal)` and `Projects(save_choice)` without a daemon
/// (HUM-538).
///
/// The fake plays a system without `/dev/kvm`: the kernel level is there,
/// not available, with `SANDBOX_045` as its reason, as the daemon answers
/// from the shared result of `doctor` (HUM-536). Asking the upstream proxy
/// is not available without `egress.proxy`, and OpenCode lies neither on
/// the host nor in the depot ([FakeStartProposal.proposalMissingAgents]).
/// The default agent is resolved as the daemon resolves it (GitHub #200):
/// the project choice, else `agent.adapter` of the configuration, else the
/// agent of the latest start in [projects], else the first agent installed,
/// else the first agent. A partial choice moves the default of every field
/// whose option pairs it carries; an empty value drops a key, as the daemon
/// does. A lock of the company policy takes the locked keys out of
/// every pair and makes every other option unavailable.
library;

import 'dart:async';

import '../../domain/domain.dart';
import '../daemon_client.dart';
import '../fake_daemon_client.dart';

/// One option of the fake before locks: value, label, pairs, reasons.
typedef _Option = (String, String, List<ChoiceValue>, List<Diagnostic>);

/// `Projects(proposal)` and `Projects(save_choice)` without a daemon.
mixin FakeStartProposal on FakeProjects {
  /// Every `proposal` asked for, in order: folder, project id and the
  /// partial choice.
  final List<(String?, String?, List<ChoiceValue>)> proposalCalls =
      <(String?, String?, List<ChoiceValue>)>[];

  /// Every `save_choice`, in order: project id, folder and the pairs.
  final List<(String?, String?, List<ChoiceValue>)> savedChoices =
      <(String?, String?, List<ChoiceValue>)>[];

  /// The saved choice of a project, by project id.
  final Map<String, List<ChoiceValue>> projectChoices =
      <String, List<ChoiceValue>>{};

  /// Locks of the company policy: field id to the policy that fixes it.
  Map<String, String> proposalLocks = <String, String>{};

  /// The notice on cloud inference of the agent `claude`, when set.
  CloudInference? proposalCloud;

  /// Whether `proposal` sends the field `agent_source` (#15); false plays a
  /// daemon before it, which names the sources only on the agent option.
  bool proposalSourceField = true;

  /// The agents of the proposal that are installed neither on this
  /// computer nor in isolation (GitHub #200).
  Set<String> proposalMissingAgents = <String>{'opencode'};

  /// When set, `proposal` answers only once it completes.
  Completer<void>? proposalHold;

  /// The configuration the fake answers `GetConfig` with.
  ConfigValues get configValues;

  /// Whether the option "Own kernel" is available; false plays a system
  /// without `/dev/kvm` (GitHub #156).
  bool proposalKernelAvailable = false;

  /// The minimum isolation level of the layers other than the project
  /// choice; `kernel` makes "Namespaces" unavailable with `SANDBOX_035`, as
  /// the daemon's `outer_floor` does (GitHub #156). A lock of the minimum
  /// itself stands under the id `min_isolation` in [proposalLocks]: it takes
  /// `sandbox.min_isolation` out of every pair and locks no field.
  IsolationLevel? proposalOuterFloor;

  /// What `save_choice` throws once instead of saving, when set.
  Diagnostic? saveChoiceFailure;

  /// What `proposal` throws once instead of answering, when set.
  Diagnostic? proposalFailure;

  int _newProjects = 0;

  /// `Projects(proposal)`.
  Future<StartProposal> projectsProposal({
    String? path,
    String? projectId,
    List<ChoiceValue> values = const <ChoiceValue>[],
  }) async {
    proposalCalls.add((path, projectId, List<ChoiceValue>.of(values)));
    final Completer<void>? hold = proposalHold;
    if (hold != null) {
      await hold.future;
    }
    if (proposalFailure case final Diagnostic failure) {
      proposalFailure = null;
      throw DaemonException(failure);
    }
    final ProjectEntry? entry = _known(path, projectId);
    final Map<String, String> chosen = <String, String>{
      for (final ChoiceValue pair
          in projectChoices[entry?.projectId] ?? const <ChoiceValue>[])
        pair.key: pair.value,
    };
    for (final ChoiceValue pair in values) {
      if (pair.value.isEmpty) {
        chosen.remove(pair.key);
      } else {
        chosen[pair.key] = pair.value;
      }
    }
    final List<ProposalField> fields = <ProposalField>[
      for (final (String id, String fallback, List<_Option> options)
          in _fields())
        _field(id, fallback, options, chosen),
    ];
    // The agent is resolved when no saved choice and no partial choice
    // names `agent.adapter`, as the daemon does. A project the fake starts
    // with may say it has a choice without the fake knowing its pairs
    // ([projectChoices]); its agent stays the one of the fields, as if the
    // unknown choice named it.
    final bool choiceUnknown =
        (entry?.hasChoice ?? false) &&
        !projectChoices.containsKey(entry?.projectId);
    if (proposalLocks['agent'] == null &&
        !choiceUnknown &&
        !chosen.containsKey('agent.adapter')) {
      fields[0] = _defaultAgent(fields.first);
    }
    final ProposalOption? agent = fields.first.chosen;
    // The source of the chosen agent as its own field, after the agent
    // (#15), as the daemon sends it.
    if (proposalSourceField) {
      fields.insert(1, _sourceField(fields.first.value, agent, chosen));
    }
    return StartProposal(
      path: entry?.path ?? path ?? '',
      displayName:
          entry?.displayName ??
          (path ?? '')
              .split('/')
              .lastWhere(
                (String part) => part.isNotEmpty,
                orElse: () => path ?? '',
              ),
      projectId: entry?.projectId ?? '',
      hasChoice: entry?.hasChoice ?? false,
      fields: List<ProposalField>.unmodifiable(fields),
      choice: List<ChoiceValue>.unmodifiable(<ChoiceValue>[
        for (final ProposalField field in fields) ...?field.chosen?.choice,
      ]),
      defaultsLine:
          'Defaults: ${<String>[for (final ProposalField field in fields)
            if (field.id != 'agent_source') _shown(field)].join(' · ')}',
      cloudInference: agent?.cloudInference,
    );
  }

  /// `Projects(save_choice)`: by id, or by folder, which registers a folder
  /// the register does not know, without a start (contract 1.59).
  Future<ProjectEntry> projectsSaveChoice({
    String? projectId,
    String? path,
    required List<ChoiceValue> values,
  }) async {
    projectsCalls.add('save_choice');
    savedChoices.add((projectId, path, List<ChoiceValue>.of(values)));
    if (saveChoiceFailure case final Diagnostic failure) {
      saveChoiceFailure = null;
      throw DaemonException(failure);
    }
    ProjectEntry? entry = _known(path, projectId);
    if (entry == null) {
      if (projectId != null && projectId.isNotEmpty) {
        throw DaemonException(
          Diagnostic(
            code: 'CONFIG_003',
            severity: Severity.error,
            why: 'no project "$projectId" is known to this background service',
          ),
        );
      }
      final String folder = path ?? '';
      entry = ProjectEntry(
        projectId: 'fake-project-${++_newProjects}',
        path: folder,
        displayName: folder
            .split('/')
            .lastWhere((String part) => part.isNotEmpty, orElse: () => folder),
        hasChoice: values.isNotEmpty,
      );
      projects = <ProjectEntry>[entry, ...projects];
    } else {
      final ProjectEntry known = entry;
      entry = ProjectEntry(
        projectId: known.projectId,
        path: known.path,
        displayName: known.displayName,
        lastStarted: known.lastStarted,
        lastAgent: known.lastAgent,
        runs: known.runs,
        running: known.running,
        sessionId: known.sessionId,
        changesWaiting: known.changesWaiting,
        missing: known.missing,
        hasChoice: values.isNotEmpty,
      );
      projects = <ProjectEntry>[
        for (final ProjectEntry each in projects)
          each.projectId == known.projectId ? entry : each,
      ];
    }
    projectChoices[entry.projectId] = List<ChoiceValue>.unmodifiable(values);
    return entry;
  }

  ProjectEntry? _known(String? path, String? projectId) {
    for (final ProjectEntry entry in projects) {
      if (entry.replaced) {
        continue;
      }
      if (projectId != null && projectId.isNotEmpty) {
        if (entry.projectId == projectId) {
          return entry;
        }
      } else if (path != null && entry.path == path) {
        return entry;
      }
    }
    return null;
  }

  static List<ChoiceValue> _pairs(Map<String, String> pairs) => <ChoiceValue>[
    for (final MapEntry<String, String> pair in pairs.entries)
      ChoiceValue(pair.key, pair.value),
  ];

  static Diagnostic _blocking(String code, String why) =>
      Diagnostic(code: code, severity: Severity.blocking, why: why);

  /// The agent of the defaults when the project does not name one
  /// (GitHub #200): the one the configuration sets, else the agent of the
  /// latest start while it is installed, else the first agent installed,
  /// with the rule as the origin; else the first agent of the daemon's registry, the first
  /// option, with origin `default`.
  ProposalField _defaultAgent(ProposalField agent) {
    final String set = configValues.agentAdapter;
    if (configValues.isSet(FormKeys.agentAdapter) &&
        agent.options.any((ProposalOption o) => o.value == set)) {
      return ProposalField(
        id: agent.id,
        keys: agent.keys,
        value: set,
        origin: configValues.origins[FormKeys.agentAdapter]!,
        lock: agent.lock,
        options: agent.options,
      );
    }
    ProjectEntry? latest;
    for (final ProjectEntry entry in projects) {
      final DateTime? started = entry.lastStarted;
      if (started == null || entry.lastAgent.isEmpty) {
        continue;
      }
      if (latest == null || started.isAfter(latest.lastStarted!)) {
        latest = entry;
      }
    }
    final List<String> installed = <String>[
      for (final ProposalOption option in agent.options)
        if (option.available) option.value,
    ];
    final String? last = latest?.lastAgent;
    final (String, String) picked = last != null && installed.contains(last)
        ? (last, 'last_used')
        : installed.isEmpty
        ? (agent.options.isEmpty ? '' : agent.options.first.value, 'default')
        : (
            installed.first,
            installed.length == 1 ? 'only_installed' : 'first_installed',
          );
    return ProposalField(
      id: agent.id,
      keys: agent.keys,
      value: picked.$1,
      origin: picked.$2,
      lock: agent.lock,
      options: agent.options,
    );
  }

  /// The fields of the fake system: id, default and options.
  List<(String, String, List<_Option>)>
  _fields() => <(String, String, List<_Option>)>[
    (
      'agent',
      'claude',
      <_Option>[
        for (final (String id, String label) in const <(String, String)>[
          ('claude', 'Claude Code'),
          ('codex', 'Codex'),
          ('opencode', 'OpenCode'),
        ])
          (
            id,
            label,
            _pairs(<String, String>{'agent.adapter': id}),
            <Diagnostic>[
              if (proposalMissingAgents.contains(id))
                _blocking(
                  'AGENT_001',
                  '$id is not on this computer: neither in the PATH of the '
                      'background service nor in the program folders of the '
                      'user',
                ),
            ],
          ),
      ],
    ),
    (
      'folder_mode',
      'disposable',
      <_Option>[
        (
          'disposable',
          'Working copy',
          _pairs(<String, String>{
            'sandbox.mode': 'disposable',
            'sandbox.work_mode': 'rw',
          }),
          const <Diagnostic>[],
        ),
        (
          'rw',
          'Direct into the project folder',
          _pairs(<String, String>{
            'sandbox.mode': 'direct',
            'sandbox.work_mode': 'rw',
          }),
          const <Diagnostic>[],
        ),
        (
          'ro',
          'Read only',
          _pairs(<String, String>{
            'sandbox.mode': 'direct',
            'sandbox.work_mode': 'ro',
          }),
          const <Diagnostic>[],
        ),
      ],
    ),
    // Je Stufe eine Option mit ihrem Namen als Wert, von schwach nach
    // stark; jede schreibt Backend und Untergrenze (GitHub #156). Die
    // Kernel-Richtlinie gibt es unter Linux nicht.
    (
      'isolation',
      'namespaces',
      <_Option>[
        (
          'policy',
          'Kernel policy',
          const <ChoiceValue>[],
          <Diagnostic>[
            _blocking(
              'SANDBOX_034',
              'the isolation level "Kernel policy" exists only on macOS '
                  '(Seatbelt)',
            ),
          ],
        ),
        (
          'namespaces',
          'Namespaces (shared kernel)',
          _pairs(<String, String>{
            'sandbox.backend': 'auto',
            if (proposalLocks['min_isolation'] == null)
              'sandbox.min_isolation': 'namespaces',
          }),
          <Diagnostic>[
            if (proposalOuterFloor == IsolationLevel.kernel)
              _blocking(
                'SANDBOX_035',
                'the backend of the system isolates at namespaces, below the '
                    'floor kernel',
              ),
          ],
        ),
        (
          'kernel',
          'Own kernel',
          _pairs(<String, String>{
            'sandbox.backend': FakeSandboxBackends.kernelBackendName,
            if (proposalLocks['min_isolation'] == null)
              'sandbox.min_isolation': 'kernel',
          }),
          <Diagnostic>[
            if (!proposalKernelAvailable)
              _blocking(
                'SANDBOX_045',
                'the isolation level "Own kernel" needs /dev/kvm for '
                    'hardware virtualization, and there is none: '
                    'virtualization is off in the firmware, or the module of '
                    'the processor is not loaded; nothing starts, and no '
                    'other backend takes over',
              ),
          ],
        ),
      ],
    ),
    (
      'ask_mode',
      'ui',
      <_Option>[
        (
          'ui',
          'ask in the app',
          _pairs(<String, String>{'hold.ask_mode': 'ui'}),
          const <Diagnostic>[],
        ),
        (
          'terminal',
          'ask in the terminal',
          _pairs(<String, String>{'hold.ask_mode': 'terminal'}),
          const <Diagnostic>[],
        ),
        (
          'none',
          'do not ask',
          _pairs(<String, String>{'hold.ask_mode': 'none'}),
          const <Diagnostic>[],
        ),
        (
          'upstream',
          'ask the upstream proxy',
          _pairs(<String, String>{'hold.ask_mode': 'upstream'}),
          <Diagnostic>[
            _blocking(
              'CONFIG_003',
              'asking the upstream proxy needs egress.proxy, and none is '
                  'set; requests without a rule would have no one to '
                  'decide them',
            ),
          ],
        ),
      ],
    ),
    (
      'llm_server',
      'local',
      <_Option>[
        (
          'local',
          'local',
          _pairs(<String, String>{'llm.server': 'local'}),
          const <Diagnostic>[],
        ),
      ],
    ),
    (
      'profile',
      'default',
      <_Option>[
        (
          'default',
          'default',
          _pairs(<String, String>{'sandbox.profile': 'default'}),
          const <Diagnostic>[],
        ),
        (
          'strict',
          'strict',
          _pairs(<String, String>{'sandbox.profile': 'strict'}),
          const <Diagnostic>[],
        ),
      ],
    ),
  ];

  ProposalField _field(
    String id,
    String fallback,
    List<_Option> options,
    Map<String, String> chosen,
  ) {
    final String? lockedBy = proposalLocks[id];
    String value = fallback;
    for (final (String option, _, List<ChoiceValue> pairs, _) in options) {
      // Eine Option ohne Paare (eine Stufe, die es hier nicht gibt) ist nie
      // die gewählte.
      if (pairs.isNotEmpty &&
          pairs.every((ChoiceValue p) => chosen[p.key] == p.value)) {
        value = option;
      }
    }
    if (lockedBy != null) {
      value = fallback;
    }
    final List<String> keys = <String>{
      for (final (_, _, List<ChoiceValue> pairs, _) in options)
        for (final ChoiceValue pair in pairs) pair.key,
    }.toList(growable: false);
    return ProposalField(
      id: id,
      keys: keys,
      value: value,
      origin: lockedBy != null
          ? 'policy'
          : (value == fallback ? 'default' : 'project-choice'),
      lock: lockedBy == null
          ? null
          : SettingsLock(
              lockedBy: lockedBy,
              reason: 'your company fixes ${keys.first} to $fallback',
            ),
      options: <ProposalOption>[
        for (final (
              String option,
              String label,
              List<ChoiceValue> pairs,
              List<Diagnostic> reasons,
            )
            in options)
          _option(id, option, label, pairs, reasons, lockedBy, fallback),
      ],
    );
  }

  ProposalOption _option(
    String field,
    String value,
    String label,
    List<ChoiceValue> pairs,
    List<Diagnostic> reasons,
    String? lockedBy,
    String fallback,
  ) {
    final List<Diagnostic> all = <Diagnostic>[
      ...reasons,
      if (lockedBy != null && value != fallback && pairs.isNotEmpty)
        _blocking(
          'CONFIG_003',
          'the company lock $lockedBy fixes ${pairs.first.key} to '
              '$fallback; this option is not available',
        ),
    ];
    final bool claude = field == 'agent' && value == 'claude';
    return ProposalOption(
      value: value,
      label: label,
      available: all.every(
        (Diagnostic d) =>
            d.severity != Severity.error && d.severity != Severity.blocking,
      ),
      reasons: List<Diagnostic>.unmodifiable(all),
      choice: lockedBy == null
          ? List<ChoiceValue>.unmodifiable(pairs)
          : const <ChoiceValue>[],
      source: field == 'agent' ? 'host' : '',
      sources: field == 'agent'
          ? <AgentSourceOption>[
              AgentSourceOption(
                source: 'host',
                available: reasons.isEmpty,
                reasons: reasons,
                selected: true,
              ),
              AgentSourceOption(
                source: 'depot',
                available: false,
                reasons: <Diagnostic>[
                  _blocking(
                    'AGENT_009',
                    '$value is not installed in isolation',
                  ),
                ],
              ),
            ]
          : const <AgentSourceOption>[],
      cloudInference: claude ? proposalCloud : null,
    );
  }

  /// The field `agent_source` of [agentId]: `host` with the agent's own
  /// reasons, and `depot`, which the fake never holds. A lock under the id
  /// `agent_source` in [proposalLocks] fixes it to the depot, read-only,
  /// with the policy named and `host` not available.
  ProposalField _sourceField(
    String agentId,
    ProposalOption? agent,
    Map<String, String> chosen,
  ) {
    final String key = 'agents.$agentId.source';
    final String? lockedBy = proposalLocks['agent_source'];
    final String value = lockedBy != null ? 'depot' : (chosen[key] ?? 'host');
    final List<Diagnostic> hostReasons = <Diagnostic>[
      ...?agent?.reasons,
      if (lockedBy != null)
        _blocking(
          'AGENT_010',
          'the company lock $lockedBy fixes the source of the agent '
              '$agentId to the isolated installation; the source on this '
              'computer is refused',
        ),
    ];
    final List<Diagnostic> depotReasons = <Diagnostic>[
      _blocking('AGENT_013', '$agentId is not installed in isolation'),
    ];
    ProposalOption option(
      String source,
      String label,
      List<Diagnostic> reasons,
    ) => ProposalOption(
      value: source,
      label: label,
      available: reasons.every(
        (Diagnostic d) =>
            d.severity != Severity.error && d.severity != Severity.blocking,
      ),
      reasons: List<Diagnostic>.unmodifiable(reasons),
      choice: lockedBy == null
          ? <ChoiceValue>[ChoiceValue(key, source)]
          : const <ChoiceValue>[],
    );
    return ProposalField(
      id: 'agent_source',
      keys: <String>[key],
      value: value,
      origin: lockedBy != null
          ? 'policy'
          : (chosen.containsKey(key) ? 'project-choice' : 'default'),
      lock: lockedBy == null
          ? null
          : SettingsLock(
              lockedBy: lockedBy,
              reason: 'your company fixes $key to depot',
            ),
      options: <ProposalOption>[
        option('host', 'on this computer', hostReasons),
        option('depot', 'installed in isolation', depotReasons),
      ],
    );
  }

  static String _shown(ProposalField field) {
    final ProposalOption? option = field.chosen;
    if (option == null) {
      return '${field.id} unset';
    }
    return switch (field.id) {
      'agent' when option.source == 'depot' =>
        '${option.label} installed in isolation',
      'agent' when option.source == 'host' =>
        '${option.label} on this computer',
      'agent' => option.label,
      'llm_server' => 'model server ${option.label}',
      'profile' => 'profile ${option.label}',
      _ => option.label,
    };
  }
}
