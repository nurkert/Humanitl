/// Das Banner über einer eingefrorenen Warteschlange (HUM-044).
///
/// Es erscheint genau dann, wenn eine Verbindung, die stand, gebrochen ist.
/// Der Setup-Bildschirm übernimmt in diesem Fall nicht: Wer zwölf wartende
/// Anfragen auf dem Schirm hat, verlöre sonst den Bildschirm und erführe
/// nicht, was mit dem Agenten passiert ist (`docs/UX.md` 4.2, Fall 4).
///
/// Das Banner trägt die drei Dinge, die dieser Fall verlangt: die Folge für
/// den Agenten, den Grund aus dem `Diagnostic` hinter „Details" (GitHub #325)
/// und **eine** Aktion, „Erneut
/// verbinden". Kein Schließen: Der Zustand geht nicht weg, weil jemand das
/// Banner wegklickt, und ein Banner, das man schließen kann, ließe einen
/// stehengebliebenen Bildschirm ohne Erklärung zurück.
///
/// Solange eine Verbindung, die eben noch stand, in ihrer Frist ist
/// (`ConnectionFrozen.settling`, HUM-385), sagt das Banner ruhig, dass das
/// Fenster neu verbindet: ohne Warnfarbe, ohne den Satz des Transports und
/// ohne Knopf, denn der nächste Versuch läuft schon. Die Folge für die
/// Warteschlange steht trotzdem da; sie gilt auch für zwei Sekunden. Endet die
/// Frist ohne Antwort, wird daraus das Banner von oben, mit Grund und Knopf.
library;

import 'package:flutter/widgets.dart';

import '../../../core/domain/domain.dart';
import '../../../core/ui/details_disclosure.dart';
import '../../../core/ui/ui.dart';
import '../../../l10n/l10n.dart';

/// Das Banner.
class FrozenBanner extends StatelessWidget {
  /// Zeigt [diagnostic] als Grund und ruft [onReconnect] für den einen Knopf.
  const FrozenBanner({
    required this.diagnostic,
    required this.onReconnect,
    this.settling = false,
    this.consequence,
    super.key,
  });

  /// True while the window takes a connection that stood a moment ago up
  /// again, within its grace (HUM-385).
  final bool settling;

  /// Warum die Verbindung weg ist. Der Text kommt aus dem Transport oder aus
  /// dem Daemon und wird hier nicht ersetzt (`docs/UX.md` 4.4).
  final Diagnostic diagnostic;

  /// Versucht die Verbindung erneut.
  final VoidCallback onReconnect;

  /// Die Folge, wo sie nicht die der Warteschlange ist: Über dem Startfenster
  /// steht keine Warteschlange, dort sagt das Banner, was ausbleibt (#149).
  /// Null nimmt den Satz der Shell.
  final String? consequence;

  @override
  Widget build(BuildContext context) {
    final HTokens tokens = HTheme.of(context);
    final AppLocalizations l10n = context.l10n;
    final Color tone = settling
        ? tokens.colors.fg1
        : tokens.stateTextColor(HFlowState.error);
    final String title = settling
        ? l10n.shellReconnectingTitle
        : l10n.shellFrozenTitle;
    final String consequence = this.consequence ?? l10n.shellFrozenConsequence;
    return Semantics(
      container: true,
      label: '$title. $consequence',
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: settling
              ? tokens.colors.bg1
              : HColorDerivation.tint(tokens.stateColor(HFlowState.error)),
          border: Border(bottom: BorderSide(color: tokens.colors.line)),
        ),
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: tokens.spacing.x3,
            vertical: tokens.spacing.x2,
          ),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              HGlyphIcon(
                settling ? HGlyph.hourglass : HGlyph.triangleAlert,
                size: HSize.glyph,
                color: tone,
              ),
              SizedBox(width: tokens.spacing.x2),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    Text(
                      title,
                      key: Key(
                        settling
                            ? 'shell-reconnecting-title'
                            : 'shell-frozen-title',
                      ),
                      style: tokens.typography.ui13.medium.tinted(
                        tokens.colors.fg0,
                      ),
                    ),
                    Text(
                      consequence,
                      key: const Key('shell-frozen-consequence'),
                      style: tokens.typography.ui12.tinted(tokens.colors.fg1),
                    ),
                    // Der Satz des Transports liegt hinter „Details" (GitHub
                    // #325): Auf der Fläche steht nur, was die Person angeht.
                    if (!settling && diagnostic.why.isNotEmpty)
                      DetailsDisclosure(
                        keyPrefix: 'shell-frozen',
                        lines: <String>[
                          untranslatedSentence(l10n, diagnostic.why),
                        ],
                      ),
                  ],
                ),
              ),
              if (!settling) ...<Widget>[
                SizedBox(width: tokens.spacing.x2),
                HButton(
                  key: const Key('shell-frozen-reconnect'),
                  onPressed: onReconnect,
                  child: Text(l10n.shellFrozenReconnect),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
