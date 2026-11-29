// `Sessions` from the wire into the domain (#148): the enums agree member by
// member with the wire, and a snapshot keeps every field the chip row reads.

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:humanitl/core/domain/domain.dart';
import 'package:humanitl/core/ipc/convert.dart';
import 'package:humanitl/core/ipc/generated/humanitl/v1/humanitl.pb.dart' as pb;
import 'package:protobuf/protobuf.dart' show ProtobufEnum;
import 'package:protobuf/well_known_types/google/protobuf/timestamp.pb.dart';

import 'convert_test.dart' show camel;

/// The wire members of [wire] after `_UNSPECIFIED`, in camel case, against
/// the names of [domain]; [rename] maps a wire name the domain must spell
/// differently (`default` is a keyword).
void _parity<T extends Enum>(
  List<ProtobufEnum> wire,
  List<T> domain,
  String prefix, {
  Map<String, String> rename = const <String, String>{},
}) {
  expect(
    <String>[
      for (final ProtobufEnum e in wire)
        if (e.value != 0)
          rename[camel(e.name, prefix)] ?? camel(e.name, prefix),
    ],
    <String>[for (final T e in domain) e.name],
    reason: prefix,
  );
}

Timestamp _at(int seconds) => Timestamp(seconds: Int64(seconds));

void main() {
  test('every enum of Sessions lists the wire members in wire order', () {
    _parity(pb.ServiceState.values, ServiceState.values, 'SERVICE_STATE_');
    _parity(pb.AgentSource.values, AgentOrigin.values, 'AGENT_SOURCE_');
    _parity(pb.Reach.values, Reach.values, 'REACH_');
    _parity(pb.FolderMode.values, FolderMode.values, 'FOLDER_MODE_');
    _parity(pb.NetworkMode.values, NetworkMode.values, 'NETWORK_MODE_');
    _parity(
      pb.SettingLevel.values,
      SettingLevel.values,
      'SETTING_LEVEL_',
      rename: <String, String>{'default': 'defaultLevel'},
    );
    _parity(pb.WhyOutcome.values, WhyOutcome.values, 'WHY_OUTCOME_');
  });

  test('a snapshot keeps every field the chip row reads', () {
    final pb.SessionsEvent event = pb.SessionsEvent(
      snapshot: pb.SessionStatus(
        sessionId: 's1',
        projectId: 'p1',
        projectDir: '/home/dev/project',
        revision: Int64(7),
        serverTime: _at(1000),
        holds: pb.Holds(count: 2, nearestDeadline: _at(1042)),
        agent: pb.AgentStatus(
          id: 'claude',
          version: '2.1.3',
          source: pb.AgentSource.AGENT_SOURCE_DEPOT,
        ),
        modelServer: pb.ModelServerStatus(
          name: 'llama-lan',
          level: pb.SettingLevel.SETTING_LEVEL_THIS_PROJECT,
          reach: pb.Reach.REACH_LAN,
        ),
        isolation: pb.IsolationStatus(
          level: pb.IsolationLevel.ISOLATION_LEVEL_NAMESPACES,
          backend: 'bubblewrap',
          floorMet: true,
        ),
        folder: pb.FolderStatus(mode: pb.FolderMode.FOLDER_MODE_WORKING_COPY),
        network: pb.NetworkStatus(
          mode: pb.NetworkMode.NETWORK_MODE_ASK,
          askWhere: 'ui',
          paused: true,
        ),
        changes: <pb.PendingChanges>[
          pb.PendingChanges(count: 14, since: _at(0), truncated: true),
        ],
        lastBlock: pb.LastBlock(
          flowId: 'f1',
          host: 'registry.npmjs.org',
          outcome: pb.WhyOutcome.WHY_OUTCOME_DEADLINE_PASSED,
        ),
        expiries: pb.Expiries(count: 3),
      ),
    );
    final SessionStatus status =
        (event.toDomain()! as SessionsEventSnapshot).status;
    expect(status.revision, 7);
    expect(status.holds.count, 2);
    expect(
      status.holds.nearestDeadline!.difference(status.serverTime!),
      const Duration(seconds: 42),
    );
    expect(status.agent!.source, AgentOrigin.depot);
    expect(status.modelServer!.level, SettingLevel.thisProject);
    expect(status.modelServer!.reach, Reach.lan);
    expect(status.isolation!.level, IsolationLevel.namespaces);
    expect(status.isolation!.floorMet, isTrue);
    expect(status.folder!.mode, FolderMode.workingCopy);
    expect(status.network!.paused, isTrue);
    expect(status.changes.single.truncated, isTrue);
    expect(status.lastBlock!.outcome, WhyOutcome.deadlinePassed);
    expect(status.expiries.count, 3);
  });

  test('an unknown reach stays unknown and is never read as local', () {
    final SessionStatus status = pb.SessionStatus(
      sessionId: 's1',
      modelServer: pb.ModelServerStatus(name: 'x'),
    ).toDomain();
    expect(status.modelServer!.reach, isNull);
  });

  test('ended and daemon events convert, an unset one is null', () {
    expect(
      pb.SessionsEvent(endedSessionId: 's1').toDomain(),
      const SessionsEvent.ended('s1'),
    );
    expect(
      (pb.SessionsEvent(
                daemon: pb.DaemonStatus(
                  state: pb.ServiceState.SERVICE_STATE_DEGRADED,
                  holds: 4,
                ),
              ).toDomain()!
              as SessionsEventDaemon)
          .status,
      const DaemonStatus(state: ServiceState.degraded, holds: 4),
    );
    expect(pb.SessionsEvent().toDomain(), isNull);
  });
}
