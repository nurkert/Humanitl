#!/usr/bin/env python3
"""Tests for tools/check_agent_names.py (run: python3 tools/tests/check_agent_names_test.py)."""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

ID_TABLE = '''macro_rules! with_agent_ids {
    ($callback:ident) => {
        $callback! {
            alpha => "Alpha.",
            beta => "Beta.",
        }
    };
}
'''

# Every allow-listed file with the line it allows, so no entry is stale.
ALLOWED_FILES = {
    "daemon/crates/sandbox/src/agent/mod.rs": (
        "pub use crate::agent::alpha::AlphaAdapter;\n"
        "fn builtin() {\n    vec![\n        Box::new(AlphaAdapter::new()),\n    ];\n}\n"
    ),
    "daemon/crates/sandbox/src/lib.rs": "pub use crate::agent::{\n    AlphaAdapter, Mount,\n};\n",
}


def tree(extra: dict[str, str]) -> Path:
    root = Path(tempfile.mkdtemp(prefix="agent-names-"))
    files = {**ALLOWED_FILES, "daemon/crates/core-types/src/agents.rs": ID_TABLE, **extra}
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


def check(root: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(ROOT / "tools" / "check_agent_names.py"), "--root", str(root)],
        capture_output=True, text=True, check=False,
    )


def expect(ok: bool, root: Path, what: str) -> None:
    result = check(root)
    if (result.returncode == 0) != ok:
        sys.exit(f"FAIL {what}: exit {result.returncode}\n{result.stdout}{result.stderr}")
    print(f"ok   {what}")


def main() -> None:
    # The adapter's own module, its helpers and the recipes may name it.
    expect(True, tree({
        "daemon/crates/sandbox/src/agent/alpha.rs": 'pub const ADAPTER_ID: &str = "alpha";\n',
        "daemon/crates/sandbox/src/agent/alpha_config.rs": 'const X: &str = "alpha";\n',
        "daemon/crates/sandbox/src/agent/depot/recipe.rs": 'const P: &str = "alpha";\n',
    }), "the homes of the names pass")

    # Each rule, in a file that is not a home.
    elsewhere = "daemon/crates/ipc/src/thing.rs"
    for what, line in [
        ("an id literal", 'let id = "beta";'),
        ("a module path", "let x = beta::ENV_NAME;"),
        ("a use list", "use humanitl_sandbox::agent::{alpha, beta};"),
        ("a multi-line use list", "use humanitl_sandbox::agent::{\n    beta,\n    other,\n};"),
        ("an adapter type", "let a = BetaAdapter::new();"),
        ("a setting key", 'let k = "agents.beta.source";'),
        ("an agent folder", 'let d = ".beta/bin";'),
        ("a helper module", "use crate::agent::alpha_config::render;"),
        ("a single use", "use crate::agent::beta;"),
        ("a renamed use", "use crate::agent::beta as b;"),
        ("a renamed use in a list", "use crate::agent::{beta as b, other};"),
        ("an agent field", "let w = config.agent.beta.web_access;"),
        ("an agents field", "let s = settings.agents.beta.source;"),
        ("a struct field named after an agent", "pub beta: BetaAgentConfig,"),
        ("a bare agent folder", 'let d = home.join(".beta");'),
        ("a path with the id as a segment", 'let p = "agents/beta/models.json";'),
        ("a relative path with the id", 'let p = include_str!("../../agents/beta/x.md");'),
    ]:
        expect(False, tree({elsewhere: f"fn f() {{\n    {line}\n}}\n"}), f"{what} is found")

    # Prose, comments and tests pass.
    expect(True, tree({elsewhere: (
        "// beta::ENV_NAME in a comment\n"
        "/// \"beta\" in a doc comment\n"
        'const HELP: &str = "humanitl go beta starts Beta";\n'
        'const WHY: &str = "searched in `~/.beta/bin` and `agents.beta.source`";\n'
        'const FIELD: &str = "set agent.beta.web_access to on";\n'
        "let alphabet = config.agentx.beta2;\n"
        "#[cfg(test)]\nmod tests {\n    fn t() { let x = \"beta\"; let y = beta::X; }\n}\n"
    )}), "prose, comments and test modules pass")
    expect(True, tree({
        "daemon/crates/ipc/src/thing_tests.rs": 'const X: &str = "beta";\n',
        "daemon/crates/ipc/tests/it.rs": 'const X: &str = "beta";\n',
        "daemon/crates/ipc/src/fake/data.rs": 'const X: &str = "beta";\n',
    }), "test files and fakes pass")

    # The allow-list holds exactly its lines, and a stale entry fails.
    expect(False, tree({
        "daemon/crates/config/src/model.rs": 'fn d() {\n    let x = "alpha";\n}\n',
    }), "an allow-listed file with another line fails")
    expect(False, _stale(), "a stale allow-list entry fails")
    expect(False, tree({
        "daemon/crates/config/src/model.rs": (
            'fn default() {\n    adapter: "alpha".to_owned(),\n}\n'
        ),
    }), "a fixed default agent fails (GitHub #200)")
    # GitHub #199: the settings of one agent moved to its descriptor's
    # options; a field of one agent in the config is no home any more.
    for what, files in [
        ("an agent's own config struct", {
            "daemon/crates/config/src/model.rs": "struct AgentRef {\n    pub alpha: AlphaAgentConfig,\n}\n",
        }),
        ("an agent's field read in the service", {
            "daemon/crates/ipc/src/sandbox.rs": (
                "fn f() {\n    x.with_alpha_web_access(config.agent.alpha.web_access)\n}\n"
            ),
        }),
        ("a catalog row of one agent", {
            "daemon/crates/config/src/catalog.rs": (
                '    Def::key("agents.alpha.inference", "agents", Control::Choice).next(),\n'
            ),
        }),
    ]:
        expect(False, tree(files), f"{what} fails (GitHub #199)")
    expect(True, tree({
        "daemon/crates/sandbox/src/agent/briefing.rs": (
            'const T: &str = include_str!("../../../agents/alpha/briefing.en.md");\n'
            'const F: &str = "agents/alpha/briefing.de.md";\n'
        ),
    }), "the allow-listed briefing template passes")
    expect(False, tree({
        "daemon/crates/sandbox/src/agent/briefing.rs": 'const F: &str = "agents/beta/other.md";\n',
    }), "another path in the briefing file fails")

    # The app (GitHub #198): no id and no product name in a literal of
    # app/lib, outside the fakes and comments.
    named = {"daemon/crates/sandbox/src/agent/beta.rs": '    display_name: "Beta Studio",\n'}
    app = "app/lib/features/thing.dart"
    for what, line in [
        ("an id literal in the app", "const String a = 'beta';"),
        ("an id in double quotes in the app", 'const String a = "beta";'),
        ("a key of one agent in the app", "const String k = 'agents.beta.source';"),
        ("a product name in the app", "final String n = 'Beta Studio';"),
        ("the first word of a product name", "final String n = 'Studio of Beta';"),
        ("a product name inside a sentence", "final String n = 'Start Beta Studio now';"),
        ("an id in a triple-quoted string", "const String t = \'\'\'\nbeta\n\'\'\';"),
        ("a product name in a triple double-quoted string",
         'const String t = """\nStart Beta Studio\n""";'),
        ("an id in a raw string", "const String a = r'beta';"),
        ("a name after a raw string with a backslash", "const String a = r'x\\'; final n = 'Beta Studio';"),
    ]:
        expect(False, tree({**named, app: f"void f() {{\n  {line}\n}}\n"}), f"{what} is found")
    expect(True, tree({
        **named,
        app: (
            "// 'beta' and Beta Studio in a comment\n"
            "/// 'Beta Studio' in a doc comment\n"
            "void f(String agent) {\n"
            "  final String k = 'agents.$agent.inference'; // 'beta' here too\n"
            "  final String w = 'alphabet betamax Betas';\n"
            "}\n"
        ),
        "app/lib/features/other.dart": (
            "/* a block comment: 'beta' and \"Beta Studio\"\n"
            "   over two lines /* nested 'beta' */ still 'Beta Studio' */\n"
            "const String a = 'alphabet';\n"
        ),
        "app/lib/core/ipc/fake_daemon_client.dart": "const String a = 'beta';\n",
        "app/lib/core/ipc/fake/proposal.dart": "const String n = 'Beta Studio';\n",
        "app/lib/l10n/generated/app_localizations_en.dart": "String get n => 'Beta Studio';\n",
    }), "line and block comments, interpolated keys, fakes and generated code in the app pass")

    # The real tree passes.
    result = check(ROOT)
    if result.returncode != 0:
        sys.exit(f"FAIL the repository: {result.stdout}{result.stderr}")
    print("ok   the repository passes")


def _stale() -> Path:
    files = dict(ALLOWED_FILES)
    files["daemon/crates/sandbox/src/lib.rs"] = "pub use crate::profile::Mount;\n"
    root = Path(tempfile.mkdtemp(prefix="agent-names-"))
    files["daemon/crates/core-types/src/agents.rs"] = ID_TABLE
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return root


if __name__ == "__main__":
    main()
