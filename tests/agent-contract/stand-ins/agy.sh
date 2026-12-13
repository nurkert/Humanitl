#!/bin/sh
# Der Stellvertreter für die Antigravity CLI (`agy`) im Vertragstest jedes
# Agenten (GitHub #201). Er hat die Form des echten Programms dort, wo
# Humanitl es anfasst: `--version`, keine eigene Anmeldung, der Schlüssel aus
# dem Schlüsselbund in `GEMINI_API_KEY`, `AGY_CLI_DISABLE_AUTO_UPDATE` und
# das Briefing als globale Regel `~/.gemini/GEMINI.md`.
#
# Die Zeilen `# contract:` sind Daten: Der Test hält sie gegen das Register
# der Adapter (`daemon/crates/ipc/tests/agent_contract.rs`), dort steht auch,
# was jede Zeile `contract:` einer Sitzung bedeutet. `{marker}` in
# `login-input` ersetzt der Test durch einen Wert dieses Laufs.
#
# contract: agent agy
# contract: covers isolated-install login:api-key-only own-key update-off
# contract: vendor-source https://antigravity.google/cli/install.sh
# contract: vendor-program .local/bin/agy
# contract: update-off AGY_CLI_DISABLE_AUTO_UPDATE=true
case "${1:-}" in
--version)
    echo "agy 9.0.1 (contract stand-in)"
    exit 0
    ;;
esac
# Was die Sitzung an der Stelle des echten Agenten gelesen hat, als `cksum`
# (CRC und Länge), nie der Wert selbst; `none`, wenn dort nichts ist. Die
# Werte sind je Lauf zufällig, der Test rechnet nach; ein Stellvertreter, der
# nur behauptet, fällt durch.
sum_of() { if [ -n "$1" ]; then printf '%s' "$1" | cksum | awk '{print $1 "-" $2}'; else echo none; fi; }
file_sum() { if [ -f "$1" ]; then cksum < "$1" | awk '{print $1 "-" $2}'; else echo none; fi; }
line_sum() { line=; [ -f "$1" ] && IFS= read -r line < "$1"; sum_of "$line"; }
numbers() { if [ -f "$1" ]; then grep -o '[0-9]\{3,\}' "$1" | sort -un | tr '\n' ' ' | sed 's/ $//'; else echo none; fi; }
echo "contract: briefing $(numbers "$HOME/.gemini/GEMINI.md")"
echo "contract: update-off AGY_CLI_DISABLE_AUTO_UPDATE=${AGY_CLI_DISABLE_AUTO_UPDATE:-}"
echo "contract: own-key $(sum_of "${GEMINI_API_KEY:-}")"
echo "contract: ready"
