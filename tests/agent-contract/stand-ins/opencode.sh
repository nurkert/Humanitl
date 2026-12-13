#!/bin/sh
# Der Stellvertreter für OpenCode im Vertragstest jedes Agenten (GitHub
# #201). Er hat die Form des echten Programms dort, wo Humanitl es anfasst:
# `--version`, die Anmeldung `auth login`, die im Terminal nach Anbieter und
# Schlüssel fragt und `opencode/auth.json` in der Form von OpenCode unter
# `XDG_DATA_HOME` schreibt, `OPENCODE_DISABLE_AUTOUPDATE`, das Briefing als
# `AGENTS.md` im Konfigurationsordner und der Schlüssel des Modellservers als
# Datei, die die Konfiguration des Adapters nennt.
#
# Die Zeilen `# contract:` sind Daten: Der Test hält sie gegen das Register
# der Adapter (`daemon/crates/ipc/tests/agent_contract.rs`), dort steht auch,
# was jede Zeile `contract:` einer Sitzung bedeutet. `{marker}` in
# `login-input` ersetzt der Test durch einen Wert dieses Laufs.
#
# contract: agent opencode
# contract: covers isolated-install login:terminal-prompt credential-file model-server own-inference config-dir update-off
# contract: vendor-source https://opencode.ai/install
# contract: vendor-program .opencode/bin/opencode
# contract: login-args auth login
# contract: login-input contract-provider
# contract: login-input {marker}
# contract: config-env XDG_DATA_HOME
# contract: update-off OPENCODE_DISABLE_AUTOUPDATE=true
case "${1:-}" in
--version)
    echo "9.0.1"
    exit 0
    ;;
auth)
    if [ "${2:-}" = login ]; then
        printf 'Select provider > '
        IFS= read -r provider
        printf 'Enter your API key > '
        IFS= read -r key
        mkdir -p "$XDG_DATA_HOME/opencode"
        printf '{"%s":{"type":"api","key":"%s"}}' "$provider" "$key" > "$XDG_DATA_HOME/opencode/auth.json"
        chmod 0600 "$XDG_DATA_HOME/opencode/auth.json"
        echo "Login successful"
        exit 0
    fi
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
config_home=${XDG_CONFIG_HOME:-$HOME/.config}
echo "contract: briefing $(numbers "$config_home/opencode/AGENTS.md")"
echo "contract: config-dir $(file_sum "${XDG_DATA_HOME:-/nonexistent}/contract-201")"
echo "contract: update-off OPENCODE_DISABLE_AUTOUPDATE=${OPENCODE_DISABLE_AUTOUPDATE:-}"
echo "contract: credential-file $(file_sum "${XDG_DATA_HOME:-/nonexistent}/opencode/auth.json")"
echo "contract: model-key $(line_sum /etc/humanitl/opencode/llm-api-key)"
echo "contract: ready"
