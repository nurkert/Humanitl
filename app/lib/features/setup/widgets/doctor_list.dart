/// The eleven lines of `humanitl doctor`, as the setup screen shows them
/// (HUM-075, HUM-044).
///
/// The daemon answers `Doctor()` with one line per precondition, in display
/// order, each with a status, the evidence it measured and -- for every line
/// that is not green -- a finding with cause and proposal; a green line can
/// carry a notice (see below). This widget draws
/// that list and nothing else. It sorts nothing, hides nothing and judges
/// nothing: a line this build does not know by name keeps its identifier as
/// its heading and stays in the list, because a daemon that grew a twelfth
/// check must be able to show it (ADR-018).
///
/// The two lines with a row of their own on the screen -- `daemon` and `llm` --
/// do not reach this widget. Which two those are, and therefore how many lines
/// the heading over this list promises, is decided in one place:
/// `machineLines` in `providers/setup_provider.dart`.
///
/// # A notice is not a finding
///
/// Since GitHub #265 an `ok` line can carry a finding of severity `info`: a
/// notice about something that needs nothing from the person, such as a
/// program missing only for an agent nobody chose. Such a line keeps its
/// green mark and gets no fix -- an install command for an agent nobody uses
/// would be an invitation to do something pointless. Its reason stands under
/// the evidence in quiet grey, the daemon's own sentence behind "Details"
/// (GitHub #289).
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/details_disclosure.dart';
import '../../../core/ui/diagnostic_reason_text.dart';
import '../../../core/ui/fix_control.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../providers/setup_provider.dart';
import '../setup_text.dart';
import 'setup_check_row.dart';

/// The heading of a line, by its identifier.
typedef DoctorTitle = String Function(AppLocalizations l10n, String id);

/// The list of doctor lines.
class DoctorList extends StatelessWidget {
  /// Creates the list for [checks].
  const DoctorList({
    required this.checks,
    this.titleOf = _machineTitle,
    super.key,
  });

  /// The lines, in the order the daemon sent them.
  final List<DoctorCheck> checks;

  /// The heading of each line: the machine's words by default, the words of
  /// a backend group for its lines (HUM-436).
  final DoctorTitle titleOf;

  static String _machineTitle(AppLocalizations l10n, String id) =>
      doctorCheckTitle(l10n, id);

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    if (checks.isEmpty) {
      return Text(
        context.l10n.setupDoctorEmpty,
        key: const Key('setup-doctor-empty'),
        style: tokens.typography.ui12.tinted(tokens.colors.fg1),
      );
    }
    return Column(
      key: const Key('setup-doctor-list'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        for (final DoctorCheck check in checks)
          _DoctorRow(check: check, titleOf: titleOf),
      ],
    );
  }
}

/// One line: mark, heading, evidence, and the finding when there is one.
class _DoctorRow extends StatelessWidget {
  const _DoctorRow({required this.check, required this.titleOf});

  final DoctorCheck check;

  final DoctorTitle titleOf;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final SetupCheckState state = doctorLineState(check);
    final Diagnostic? diagnostic = check.diagnostic;
    return Padding(
      padding: EdgeInsets.symmetric(vertical: tokens.spacing.x1),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              SetupMark(state: state),
              SizedBox(width: tokens.spacing.x2),
              SizedBox(
                width: headingWidth,
                child: Text(
                  titleOf(l10n, check.id),
                  key: Key('doctor-title-${check.id}'),
                  style: tokens.typography.ui12.tinted(tokens.colors.fg0),
                  maxLines: 2,
                ),
              ),
              SizedBox(width: tokens.spacing.x2),
              Expanded(
                child: Text(
                  check.evidence.isEmpty
                      ? setupNoEvidence(l10n, state)
                      : check.evidence,
                  key: Key('doctor-evidence-${check.id}'),
                  style: tokens.typography.mono12.tinted(tokens.colors.fg1),
                  maxLines: 3,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ],
          ),
          // Ein Hinweis auf einer grünen Zeile zeigt seinen Grund leise und
          // keinen Vorschlag (#289). Ein Befund sonst nur seinen Vorschlag,
          // keine ganze Karte: Elf Karten untereinander wären elfmal dasselbe
          // Gerüst um je einen Satz. Sein Grund steht im Beleg darüber, und
          // der Vorschlag ist das, was jemand anfassen kann (`docs/UX.md` 4.4).
          if (diagnostic != null && check.isNotice)
            Padding(
              padding: EdgeInsets.only(
                left: SetupMark.size + tokens.spacing.x2,
                top: tokens.spacing.x1,
              ),
              child: _Notice(id: check.id, diagnostic: diagnostic),
            )
          else if (diagnostic?.fix != null)
            Padding(
              padding: EdgeInsets.only(
                left: SetupMark.size + tokens.spacing.x2,
                top: tokens.spacing.x1,
              ),
              child: FixControl(
                fix: diagnostic?.fix,
                copyKey: Key('doctor-fix-${check.id}'),
                subject: titleOf(l10n, check.id),
              ),
            ),
        ],
      ),
    );
  }

  /// Width of the heading column, so eleven headings line up. The longest one,
  /// German, needs it for its two lines (GitHub #318).
  static const double headingWidth = 140;
}

/// The reason of a notice on an `ok` line: the title of its finding in the
/// person's language, in the grey of secondary text, and the rest behind a
/// quiet "Details". No fix, no colour of a warning (GitHub #289).
///
/// Keys: the title is `doctor-notice-<id>`, toggle and opened text follow
/// [DetailsDisclosure] with that key as their prefix.
class _Notice extends StatelessWidget {
  const _Notice({required this.id, required this.diagnostic});

  final String id;

  final Diagnostic diagnostic;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final DiagnosticReasonText text = DiagnosticReasonText.of(diagnostic, l10n);
    // Ein Code, den diese Version nicht kennt, bekäme den Titel eines
    // gescheiterten Schritts; neben einer grünen Marke wäre das falsch.
    final bool known = diagnosticTexts(l10n, diagnostic.code) != null;
    final String title = known ? text.title : l10n.doctorNoticeUnknownTitle;
    // Der eigene Satz des Daemons sagt, was genau fehlt; ohne ihn steht der
    // allgemeine Grund des Codes hinter „Details".
    final String more = text.sentence ?? text.cause;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: <Widget>[
        Text(
          title,
          key: Key('doctor-notice-$id'),
          // `fg1`, nicht `fg2`: leise, aber mit 4,5:1 lesbar (`docs/UX.md` 6).
          style: tokens.typography.ui12.tinted(tokens.colors.fg1),
        ),
        if (more.isNotEmpty)
          DetailsDisclosure(
            keyPrefix: 'doctor-notice-$id',
            lines: <String>[more],
          ),
      ],
    );
  }
}
