/// One step of the setup onboarding: one line while it needs nobody, an open
/// panel while it is the step in front (HUM-044, HUM-287).
///
/// The four steps are the same shape on purpose. The mark is always in the
/// same place, the title always beside it, and what follows the title is
/// always the evidence of that step -- somebody who has read one line has read
/// all four (CONVENTIONS 4.13, Vorhersagbarkeit).
///
/// # Closed, or open
///
/// A closed step says its name, its state in words and one line below: what
/// was measured, or what the step is for. At its right edge stand "Details"
/// and, where a blocking step has one, the button of its remedy. The step in front is open and holds its controls, its
/// finding and its action over the full width; code, path, log and command
/// stand behind "Details" (GitHub #317). Which step is in front, the screen
/// decides (`setup_screen.dart`); this widget only draws it.
///
/// # The mark says three things, and colour is only one of them
///
/// Shape, colour and word all carry the state (`docs/UX.md` 3.3). The shape is
/// the part that matters most here: **a state that was measured is a disc, a
/// state that was not is a ring.** That is the same idiom the isolation panel
/// uses for a guarantee nobody measured (`sandbox_text.dart`,
/// `isolationSegmentFilled`), and it exists because a check that could not run
/// must never be readable as a paler version of one that passed.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/details_disclosure.dart';
import '../../../core/ui/finding_details.dart';
import '../../../core/ui/fix_control.dart';
import '../../../core/ui/stage/stage_frame.dart';
import '../../../core/ui/stage/stage_steps.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';
import '../providers/setup_provider.dart';
import '../setup_text.dart';

/// How the screen wants one step drawn.
@immutable
class SetupStepView {
  /// Creates the view of one step.
  const SetupStepView({
    this.open = false,
    this.current = false,
    this.onToggle,
    this.next,
    this.calm,
  });

  /// An open step that is the one in front, for a screen that shows a single
  /// step on its own.
  static const SetupStepView focused = SetupStepView(open: true, current: true);

  /// True when the step is drawn open.
  final bool open;

  /// True for the first step that needs the person. Its action is the
  /// primary button and takes the focus; at most one step has it.
  final bool current;

  /// Opens or folds the step; null for the step in front, which stays open
  /// while it needs the person.
  final VoidCallback? onToggle;

  /// The sentence beside the primary action that names the step after this
  /// one, or null.
  final String? next;

  /// What stands in place of the state word where the step has no verdict
  /// yet and needs none: the service does not run, or the start window asks
  /// (GitHub #317). The mark is the ring of a step nobody measured then.
  final String? calm;
}

/// One step of the onboarding.
class SetupCheckRow extends StatelessWidget {
  /// Creates the step for [check].
  const SetupCheckRow({
    required this.check,
    required this.title,
    this.view = SetupStepView.focused,
    this.body,
    this.below,
    this.summary,
    this.actions = const <Widget>[],
    this.lineAction,
    this.showDiagnostic = true,
    this.foldDiagnostic = false,
    this.foldedLine,
    this.foldedAction,
    this.about = false,
    this.primaryFix = false,
    this.onChooseFolder,
    this.chooseFolderLocked,
    this.notice,
    super.key,
  });

  /// What this step says.
  final SetupCheck check;

  /// The heading, already localised.
  final String title;

  /// Open or one line, in front or not.
  final SetupStepView view;

  /// What stands in the open step instead of the evidence line: the step's
  /// own controls, with the evidence among them.
  final Widget? body;

  /// What stands under finding and actions of the open step, such as the
  /// lines the verdict was made from.
  final Widget? below;

  /// The evidence on the one line, instead of the one this widget builds
  /// from [SetupCheck.detail].
  final String? summary;

  /// The buttons of the open step, under its finding.
  final List<Widget> actions;

  /// A button on the one line, for a step that blocks but is not in front:
  /// its remedy stays one click away without opening it.
  final Widget? lineAction;

  /// False for a step that draws its finding itself.
  final bool showDiagnostic;

  /// True for a step that says in its body what to do: code, cause and path
  /// of its finding then only stand behind "Details".
  final bool foldDiagnostic;

  /// One more line behind those "Details", or null.
  final String? foldedLine;

  /// What stands under those lines, such as the command a button runs.
  final Widget? foldedAction;

  /// True for a step whose body says how it stands: under the title then
  /// stands what the step is for.
  final bool about;

  /// True when the fix of the finding is the primary action of this step.
  final bool primaryFix;

  /// Why the folder button of the finding is off ([FixControl.chooseFolderLocked],
  /// HUM-282). Null on every step but a locked project step.
  final String? chooseFolderLocked;

  /// A finding of this screen's own controls, drawn above the step's finding:
  /// the folder dialog that did not open (`UI_003`, HUM-282). It does not
  /// change the state of the step; the step still says what was measured.
  final Diagnostic? notice;

  /// Opens the folder chooser, for a finding whose fix is another folder
  /// ([FixControl.onChooseFolder], HUM-262). Null on every step but the
  /// project step.
  final VoidCallback? onChooseFolder;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    return Column(
      key: Key('setup-step-${check.kind.name}'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Padding(
          padding: EdgeInsets.symmetric(vertical: tokens.spacing.x3),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              MarkOnLine(
                child: SetupMark(
                  state: view.calm == null
                      ? check.state
                      : SetupCheckState.unmeasured,
                ),
              ),
              SizedBox(width: tokens.spacing.x3),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    _head(context, tokens),
                    if (view.open)
                      Padding(
                        key: Key('setup-open-${check.kind.name}'),
                        padding: EdgeInsets.only(
                          top: tokens.spacing.x3,
                          bottom: tokens.spacing.x2,
                        ),
                        child: _opened(context, tokens),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
        const HHairline(),
      ],
    );
  }

  /// Title and state word, below them what the step is about or found, and
  /// at the right edge "Details" and the remedy.
  Widget _head(BuildContext context, HTokens tokens) {
    final AppLocalizations l10n = context.l10n;
    final VoidCallback? toggle = view.onToggle;
    final String? calm = view.calm;
    final Widget? action = view.open ? null : lineAction;
    final String? headline = view.open && !about
        ? setupStepHeadline(l10n, check)
        : null;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              // Bei großer Schrift steht das Wort unter dem Titel.
              Wrap(
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: tokens.spacing.x3,
                children: <Widget>[
                  Text(
                    title,
                    style: tokens.typography.ui13.semibold.tinted(
                      tokens.colors.fg0,
                    ),
                  ),
                  // Das Wort steht immer neben der Marke: eine Farbe allein
                  // ist kein Zustand (`docs/UX.md` 3.3).
                  Text(
                    calm ?? setupStateLabel(l10n, check.state),
                    key: Key('setup-state-${check.kind.name}'),
                    style: tokens.typography.ui12.tinted(
                      calm == null
                          ? setupStateTextColor(tokens, check.state)
                          : tokens.colors.fg1,
                    ),
                  ),
                ],
              ),
              SizedBox(height: tokens.spacing.x1),
              if (headline != null)
                Text(
                  headline,
                  key: Key('setup-headline-${check.kind.name}'),
                  style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                )
              else if (view.open || calm != null)
                Text(
                  setupCheckAbout(l10n, check.kind),
                  style: tokens.typography.ui13.tinted(tokens.colors.fg1),
                )
              else
                _evidence(tokens, l10n, maxLines: 1),
            ],
          ),
        ),
        Row(
          mainAxisSize: MainAxisSize.min,
          children: <Widget>[
            if (toggle != null && calm == null) ...<Widget>[
              SizedBox(width: tokens.spacing.x3),
              KeyedSubtree(
                key: Key('setup-step-toggle-${check.kind.name}'),
                child: DetailsToggle(
                  keyPrefix: 'setup-step-${check.kind.name}',
                  subject: title,
                  open: view.open,
                  onToggle: toggle,
                ),
              ),
            ],
            if (action != null) ...<Widget>[
              SizedBox(width: tokens.spacing.x3),
              action,
            ],
          ],
        ),
      ],
    );
  }

  /// What an open step holds, over its full width: controls, finding and
  /// actions.
  Widget _opened(BuildContext context, HTokens tokens) {
    final AppLocalizations l10n = context.l10n;
    final Diagnostic? diagnostic = check.diagnostic;
    final String? next = view.current ? view.next : null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        body ?? _evidence(tokens, l10n, maxLines: 2),
        if (notice case final Diagnostic notice) ...<Widget>[
          SizedBox(height: tokens.spacing.x3),
          _finding(notice, copyKey: 'setup-fix-copy-notice', primary: false),
        ],
        if (showDiagnostic &&
            !foldDiagnostic &&
            diagnostic != null) ...<Widget>[
          SizedBox(height: tokens.spacing.x3),
          _finding(
            diagnostic,
            copyKey: 'setup-fix-copy-${check.kind.name}',
            primary: view.current && primaryFix,
          ),
        ],
        if (actions.isNotEmpty || next != null) ...<Widget>[
          SizedBox(height: tokens.spacing.x3),
          StageRingOnEdge(
            child: Wrap(
              spacing: tokens.spacing.x2,
              runSpacing: tokens.spacing.x2,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                ...actions,
                if (next != null)
                  Text(
                    next,
                    key: const Key('setup-step-next'),
                    style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                  ),
              ],
            ),
          ),
        ],
        if (foldDiagnostic && diagnostic != null)
          FindingDetails(
            diagnostic: diagnostic,
            subject: title,
            also: <String>[?foldedLine],
            action: foldedAction,
          ),
        if (below case final Widget below) ...<Widget>[
          SizedBox(height: tokens.spacing.x2),
          below,
        ],
      ],
    );
  }

  /// The finding of this step, inside it.
  Widget _finding(
    Diagnostic diagnostic, {
    required String copyKey,
    required bool primary,
  }) => SetupFinding(
    diagnostic: diagnostic,
    fix: FixControl(
      fix: diagnostic.fix,
      copyKey: Key(copyKey),
      onChooseFolder: onChooseFolder,
      chooseFolderLocked: chooseFolderLocked,
      diagnosticCode: diagnostic.code,
      primary: primary,
    ),
  );

  /// The evidence line, or the sentence that says nothing was measured.
  ///
  /// On the one line of a step with a finding and no evidence it is the
  /// finding's title: the finding itself only stands in the open step, and
  /// the line must still say what is wrong. In the open step it is nothing
  /// then, because the finding right under it carries code, cause and fix,
  /// and a line above it claiming "no detail" would be plainly false.
  Widget _evidence(
    HTokens tokens,
    AppLocalizations l10n, {
    required int maxLines,
  }) {
    final DaemonInfo? daemon = check.daemon;
    final Diagnostic? diagnostic = check.diagnostic;
    final String text;
    TextStyle style = tokens.typography.ui12;
    if (summary case final String summary) {
      text = summary;
    } else if (daemon != null) {
      text = l10n.setupEvidenceDaemon(
        daemon.daemonVersion,
        daemon.protoVersion,
      );
    } else if (check.detail.isNotEmpty) {
      text = check.detail;
      style = tokens.typography.mono12;
    } else if (diagnostic != null && showDiagnostic) {
      if (view.open) {
        return const SizedBox.shrink();
      }
      text = setupDiagnosticText(l10n, diagnostic).$1;
    } else {
      text = setupNoEvidence(l10n, check.state);
    }
    return Text(
      text,
      key: Key('setup-evidence-${check.kind.name}'),
      style: style.tinted(
        check.isGreen || view.open || diagnostic == null
            ? tokens.colors.fg1
            : setupStateTextColor(tokens, check.state),
      ),
      maxLines: maxLines,
      overflow: TextOverflow.ellipsis,
    );
  }
}

/// One finding inside its step: what is wrong and why in plain words, the one
/// fix, and behind "Details" everything technical (`docs/UX.md` 4.4, HUM-287,
/// GitHub #317).
class SetupFinding extends StatelessWidget {
  /// Creates the finding for [diagnostic] with its [fix] control.
  const SetupFinding({required this.diagnostic, this.fix, super.key});

  /// What the daemon, or this client, found.
  final Diagnostic diagnostic;

  /// The control that carries the fix out, when there is one.
  final Widget? fix;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final (String title, String why) = setupFindingText(
      context.l10n,
      diagnostic,
    );
    final Widget? fix = this.fix;
    return Semantics(
      container: true,
      explicitChildNodes: true,
      child: Column(
        key: ValueKey<String>('setup-finding-${diagnostic.code}'),
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(
            title,
            style: tokens.typography.ui13.medium.tinted(
              setupSeverityTextColor(tokens, diagnostic.severity),
            ),
          ),
          SizedBox(height: tokens.spacing.x1),
          Text(why, style: tokens.typography.ui13.tinted(tokens.colors.fg1)),
          if (fix != null) ...<Widget>[
            SizedBox(height: tokens.spacing.x2),
            StageRingOnEdge(child: fix),
          ],
          FindingDetails(diagnostic: diagnostic, subject: title),
        ],
      ),
    );
  }
}

/// The mark of one step: a disc for a measurement, a ring for none.
class SetupMark extends StatelessWidget {
  /// Creates the mark for [state].
  const SetupMark({required this.state, super.key});

  /// Which state to draw.
  final SetupCheckState state;

  /// Edge length of the square the mark occupies.
  static const double size = HSize.glyph;

  /// Diameter of the mark inside that square.
  static const double dotSize = HSize.glyph / 2;

  /// Thickness of the ring drawn for a state nobody measured.
  static const double ringWidth = 2;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final Color color = setupStateColor(tokens, state);
    final bool filled = setupStateFilled(state);
    // Die Farbe ist das Einzige, was sich hier bewegt, und sie bewegt sich in
    // Ort: eine Zeile, die von „wird geprüft" auf „grün" springt, erklärt
    // nichts (`docs/UX.md` 2.1).
    return HAnimatedFill(
      color: color,
      builder: (BuildContext context, Color color) => SizedBox(
        width: size,
        height: size,
        child: Center(
          child: Container(
            width: dotSize,
            height: dotSize,
            decoration: BoxDecoration(
              color: filled ? color : null,
              border: filled
                  ? null
                  : Border.all(color: color, width: ringWidth),
              shape: BoxShape.circle,
            ),
          ),
        ),
      ),
    );
  }
}
