# finitum-mcp

An [MCP](https://modelcontextprotocol.io) server that gives an AI agent access to
a [Finitum](https://github.com/richardhapb/finitum) instance through an API key:
read transactions, categories, totals and the audit log, and (with a write key)
add, edit, delete and restore transactions and manage categories.

It is a single stdio binary. Everything it does is a call to the Finitum HTTP
API, so the server enforces the key's scopes and records every write in the
user's audit log. The MCP holds no data and no other credentials.

## Install

```sh
cargo install --path .
# or: cargo build --release && cp target/release/finitum-mcp ~/.local/bin/
```

## Get a key

In Finitum, open **Profile -> API Keys**, create a key (tick **Allow writes**
only if the agent should change data), and copy it. It is shown once.

## Configure

| Variable | Default | |
| --- | --- | --- |
| `FINITUM_URL` | required | API base URL, e.g. `https://finitum.example/api`. Must be `https` unless it is `localhost`; no credentials in it. |
| `FINITUM_API_KEY` | | The `fin_...` key. |
| `FINITUM_API_KEY_FILE` | | Path to a file holding the key, so it stays out of agent config files. Used when `FINITUM_API_KEY` is unset. |
| `FINITUM_READ_ONLY` | `false` | `true` hides and blocks every write tool, whatever the key allows. Accepts `1/true/yes/on` and `0/false/no/off`; anything else stops the server instead of silently allowing writes. For a hard guarantee, also use a key without the write scope. |

### Hermes

```yaml
mcp_servers:
  finitum:
    command: /home/you/.local/bin/finitum-mcp
    env:
      FINITUM_URL: https://finitum.example/api
      FINITUM_API_KEY_FILE: /home/you/.config/finitum/api-key   # chmod 600
```

### Claude Code / other clients

```sh
claude mcp add finitum -e FINITUM_URL=https://finitum.example/api \
  -e FINITUM_API_KEY_FILE=$HOME/.config/finitum/api-key -- finitum-mcp
```

## Tools

| Read (always available) | Write (needs a `write` key; hidden with `FINITUM_READ_ONLY`) |
| --- | --- |
| `get_profile`, `list_categories`, `list_expenses`, `get_expense`, `list_transferences`, `get_transference`, `spending_summary`, `audit_log` | `create_expense`, `update_expense`, `delete_expense`, `restore_expense`, `create_transference`, `update_transference`, `delete_transference`, `restore_transference`, `create_category`, `update_category`, `reset_category`, `delete_category`, `recategorize` |

Tools carry MCP annotations (`readOnlyHint`, `destructiveHint`) so clients can
ask for confirmation before destructive calls. Deletes are soft on the server
and can be undone with the matching `restore_*` tool. Tool errors (bad id,
missing scope, revoked key) come back as readable tool results, not protocol
failures.

## Security notes

- The key is sent only as `Authorization: Bearer` to `FINITUM_URL`. Redirects
  are never followed, so the key cannot be bounced to another host.
- Plain `http` is refused except for `localhost`.
- The key is never logged or included in error messages.
- Keys cannot mint other keys or change the Finitum account; revoke a key in
  the Finitum profile and it stops working immediately.

## Development

```sh
cargo test           # unit tests + stdio integration tests against a mock API
cargo clippy --all-targets -- -D warnings
```

`scripts/e2e.py` runs 40+ checks against a live Finitum API (signup, key
minting, every tool, audit trail, scopes, read-only mode, revocation). Point it
at a disposable local instance, never production: it creates a user and data.

```sh
python3 scripts/e2e.py http://127.0.0.1:9191 target/debug/finitum-mcp
```

## License

MIT. See [LICENSE](LICENSE).
