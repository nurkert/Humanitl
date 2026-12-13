#!/bin/sh
# Der Stellvertreter für pi im Vertragstest jedes Agenten (GitHub #201). Er
# hat die Form des echten Programms dort, wo Humanitl es anfasst:
# `--version`, keine eigene Anmeldung, der Schlüssel des Modellservers als
# Datei neben `models.json` im Agentenordner, `PI_OFFLINE` und
# `PI_SKIP_VERSION_CHECK`, das Briefing als `AGENTS.md` im Agentenordner.
#
# Die Zeilen `# contract:` sind Daten: Der Test hält sie gegen das Register
# der Adapter (`daemon/crates/ipc/tests/agent_contract.rs`), dort steht auch,
# was jede Zeile `contract:` einer Sitzung bedeutet. `{marker}` in
# `login-input` ersetzt der Test durch einen Wert dieses Laufs.
#
# contract: agent pi
# contract: covers isolated-install login:api-key-only model-server update-off
# contract: vendor-source npm:@earendil-works/pi-coding-agent
# contract: vendor-program .npm-global/bin/pi
# contract: vendor-version-file .npm-global/lib/node_modules/@earendil-works/pi-coding-agent/package.json
# contract: update-off PI_OFFLINE=1 PI_SKIP_VERSION_CHECK=1
case "${1:-}" in
--version)
    echo "9.0.1"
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
model_key() {
    if [ -s "$HOME/.pi/agent/models.json" ]; then line_sum /etc/humanitl/pi/llm-api-key; else echo none; fi
}
echo "contract: briefing $(numbers "$HOME/.pi/agent/AGENTS.md")"
echo "contract: update-off PI_OFFLINE=${PI_OFFLINE:-} PI_SKIP_VERSION_CHECK=${PI_SKIP_VERSION_CHECK:-}"
echo "contract: model-key $(model_key)"
echo "contract: ready"
