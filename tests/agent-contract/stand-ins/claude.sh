#!/bin/sh
# Der Stellvertreter für Claude Code im Vertragstest jedes Agenten (GitHub
# #201). Er hat die Form des echten Programms dort, wo Humanitl es anfasst:
# `--version`, die Anmeldung `setup-token` mit Adresse, eingefügtem Code und
# einem Token der Form `sk-ant-oat01-`, der Konfigurationsordner aus
# `CLAUDE_CONFIG_DIR`, `DISABLE_UPDATES`, das Briefing als verwaltetes
# `CLAUDE.md`, das Token in `CLAUDE_CODE_OAUTH_TOKEN` und der eigene
# Schlüssel in `ANTHROPIC_API_KEY`.
#
# Die Zeilen `# contract:` sind Daten: Der Test hält sie gegen das Register
# der Adapter (`daemon/crates/ipc/tests/agent_contract.rs`), dort steht auch,
# was jede Zeile `contract:` einer Sitzung bedeutet. `{marker}` in
# `login-input` ersetzt der Test durch einen Wert dieses Laufs.
#
# contract: agent claude
# contract: covers isolated-install login:pasted-code token-sign-in own-key config-dir update-off
# contract: vendor-source https://claude.ai/install.sh
# contract: vendor-program .local/bin/claude
# contract: login-args setup-token
# contract: login-input {marker}
# contract: config-env CLAUDE_CONFIG_DIR
# contract: update-off DISABLE_UPDATES=1
case "${1:-}" in
--version)
    echo "9.0.1 (Claude Code contract stand-in)"
    exit 0
    ;;
setup-token)
    echo "Open https://claude.ai/oauth/authorize?code=contract in your browser"
    printf 'Paste code here if prompted > '
    IFS= read -r code
    echo "Your OAuth token, valid for one year:"
    echo "sk-ant-oat01-$code"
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
echo "contract: briefing $(numbers /etc/claude-code/CLAUDE.md)"
echo "contract: config-dir $(file_sum "${CLAUDE_CONFIG_DIR:-/nonexistent}/contract-201")"
echo "contract: update-off DISABLE_UPDATES=${DISABLE_UPDATES:-}"
echo "contract: token $(sum_of "${CLAUDE_CODE_OAUTH_TOKEN:-}")"
echo "contract: own-key $(sum_of "${ANTHROPIC_API_KEY:-}")"
echo "contract: ready"
