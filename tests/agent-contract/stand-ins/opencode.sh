#!/bin/sh
# Der Stellvertreter für OpenCode im Vertragstest jedes Agenten (GitHub
# #201). Er hat die Form des echten Programms dort, wo Humanitl es anfasst:
# `--version` (eine Fassung ab 2), die Anmeldung `auth login`, die im
# Terminal nach Anbieter und Schlüssel fragt und sie wie OpenCode 2 in der
# eigenen Ablage unter `XDG_DATA_HOME` hält, `auth export`, das sie als
# JSON-Array von OpenCode 2 ausgibt (Humanitl macht daraus
# `opencode/auth.json`, #266), `OPENCODE_DISABLE_AUTOUPDATE`, das Briefing als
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
        # Wie OpenCode 2 (#266): Die Anmeldung landet in der eigenen
        # Ablage, nicht in `auth.json`; erst der Export gibt sie heraus.
        mkdir -p "$XDG_DATA_HOME/opencode"
        umask 077
        printf '%s\n%s\n' "$provider" "$key" > "$XDG_DATA_HOME/opencode/contract-store"
        echo "Login successful"
        exit 0
    fi
    if [ "${2:-}" = export ]; then
        # `opencode auth export` von OpenCode 2: ein JSON-Array von
        # `Credential.Entry` auf der Standardausgabe.
        { IFS= read -r provider; IFS= read -r key; } < "$XDG_DATA_HOME/opencode/contract-store" || exit 1
        printf '[{"id":"cred_contract","integrationID":"%s","label":"API key","active":true,"value":{"type":"key","key":"%s"}}]\n' "$provider" "$key"
        exit 0
    fi
    ;;
esac
# OpenCode 1.18 endet beim Start, wenn eine gespeicherte Anmeldung einen
# Provider nennt, den weder der Katalog unter `OPENCODE_MODELS_PATH` noch die
# Konfiguration kennt (GitHub #304). Ohne `ready` fällt der Gang.
auth=${XDG_DATA_HOME:-/nonexistent}/opencode/auth.json
if [ -n "${OPENCODE_MODELS_PATH:-}" ] && grep -q '"contract-provider"' "$auth" 2>/dev/null &&
    ! grep -q '"contract-provider"' "$OPENCODE_MODELS_PATH" "$OPENCODE_CONFIG" \
        "$OPENCODE_TEST_MANAGED_CONFIG_DIR/opencode.jsonc" 2>/dev/null; then
    echo "contract: the stored login names a provider OpenCode 1.18 does not find"
    exit 1
fi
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
