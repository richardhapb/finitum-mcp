"""End-to-end: Finitum API (real Postgres) <- finitum-mcp (stdio) <- this JSON-RPC driver.

Usage: python e2e_mcp.py <api_base_url> <mcp_binary>
Exits non-zero on the first failed check.
"""

import http.cookiejar
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request
import uuid

BASE, BINARY = sys.argv[1], sys.argv[2]
checks = 0


def check(cond, label):
    global checks
    checks += 1
    print(("PASS " if cond else "FAIL ") + label)
    if not cond:
        sys.exit(1)


# --- Browser session (cookie) ------------------------------------------------
jar = http.cookiejar.CookieJar()
browser = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))


def http(method, path, body=None, opener=browser, headers=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(BASE + path, data=data, method=method, headers=headers or {})
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with opener.open(req) as resp:
            return resp.status, json.loads(resp.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


user = f"e2e{uuid.uuid4().hex[:6]}"
check(http("POST", "/signup", {"username": user, "email": f"{user}@example.com", "password": "password123"})[0] == 201, "signup")
check(http("POST", "/signin", {"username": user, "password": "password123"})[0] == 200, "signin sets cookie")

status, rw = http("POST", "/api-keys", {"name": "hermes-e2e", "scopes": ["read", "write"]})
check(status == 201 and rw["key"].startswith("fin_"), "browser mints read+write key")
status, ro = http("POST", "/api-keys", {"name": "readonly-e2e", "scopes": ["read"]})
check(status == 201, "browser mints read-only key")

# A key cannot mint keys, even with write scope.
bearer = {"Authorization": f"Bearer {rw['key']}"}
check(http("POST", "/api-keys", {"name": "x", "scopes": ["read"]}, urllib.request.build_opener(), bearer)[0] == 403,
      "key cannot mint keys")


# --- MCP over stdio ----------------------------------------------------------
class Mcp:
    def __init__(self, key, read_only=False):
        env = {**os.environ, "FINITUM_URL": BASE, "FINITUM_API_KEY": key}
        env.pop("FINITUM_API_KEY_FILE", None)
        if read_only:
            env["FINITUM_READ_ONLY"] = "1"
        self.proc = subprocess.Popen([BINARY], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                     env=env, text=True)
        self.next_id = 0
        init = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                       "clientInfo": {"name": "e2e", "version": "0"}})
        assert "serverInfo" in init, init
        self.notify("notifications/initialized")

    def notify(self, method):
        self.proc.stdin.write(json.dumps({"jsonrpc": "2.0", "method": method}) + "\n")
        self.proc.stdin.flush()

    def rpc(self, method, params=None):
        self.next_id += 1
        msg = {"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params or {}}
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()
        while True:
            line = self.proc.stdout.readline()
            if not line:
                raise RuntimeError("MCP closed: " + self.proc.stderr.read())
            reply = json.loads(line)
            if reply.get("id") == self.next_id:
                if "error" in reply:
                    raise RuntimeError(reply["error"])
                return reply["result"]

    def tools(self):
        return {t["name"]: t for t in self.rpc("tools/list")["tools"]}

    def call(self, _tool, **args):
        result = self.rpc("tools/call", {"name": _tool, "arguments": args})
        text = result["content"][0]["text"]
        if result.get("isError"):
            return False, text
        return True, json.loads(text)

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(timeout=5)


mcp = Mcp(rw["key"])
tools = mcp.tools()
check(len(tools) == 21, f"21 tools listed (got {len(tools)})")
check(tools["delete_expense"]["annotations"]["destructiveHint"] is True, "delete_expense annotated destructive")
check(tools["list_expenses"]["annotations"]["readOnlyHint"] is True, "list_expenses annotated read-only")

ok, profile = mcp.call("get_profile")
check(ok and profile["username"] == user, "get_profile returns the key's user")

ok, cats = mcp.call("list_categories")
by_slug = {c["slug"]: c["id"] for c in cats}
check(ok and "general" in by_slug and "food" in by_slug, "list_categories")

ok, exp = mcp.call("create_expense", commerce="Feria Libre", amount=12500, category_id=by_slug["general"],
                   date="2026-11-15T10:00:00", description="veggies")
check(ok and exp["commerce"] == "Feria Libre", "create_expense")

ok, found = mcp.call("list_expenses", query="feria", since="2026-11-01", until="2026-12-01")
check(ok and [e["id"] for e in found] == [exp["id"]], "list_expenses with text + date filters")

ok, upd = mcp.call("update_expense", id=exp["id"], category_id=by_slug["food"])
check(ok and upd["category_slug"] == "food" and upd["description"] == "veggies", "update_expense changes only category")

ok, cleared = mcp.call("update_expense", id=exp["id"], clear_description=True)
check(ok and cleared["description"] is None, "update_expense clear_description")

ok, summary = mcp.call("spending_summary", since="2026-11-01", until="2026-12-01")
check(ok and summary["expenses"][0]["total"] == 12500 and summary["expenses"][0]["category_slug"] == "food",
      "spending_summary")

ok, _ = mcp.call("delete_expense", id=exp["id"])
check(ok, "delete_expense")
ok, after_delete = mcp.call("list_expenses")
check(ok and after_delete == [], "deleted expense hidden from list")
ok, err = mcp.call("get_expense", id=exp["id"])
check(not ok and "404" in err, "deleted expense 404 on get")

ok, log = mcp.call("audit_log", entity_type="expense", entity_id=exp["id"])
actions = [e["action"] for e in log]
check(ok and actions == ["expense.delete", "expense.update", "expense.update", "expense.create"],
      f"audit trail for the expense: {actions}")
check(all(e["actor_type"] == "api_key" and e["api_key_id"] == rw["id"] for e in log), "audit attributes the key")
check(log[0]["before"]["commerce"] == "Feria Libre", "delete entry keeps the before snapshot")
check(log[0]["user_agent"] is None and log[0]["ip"] is None, "keys do not see IPs/user agents in the audit")
_, owner_view = http("GET", f"/audit?entity_type=expense&entity_id={exp['id']}")
check(owner_view[0]["user_agent"].startswith("finitum-mcp/"), "audit records the MCP user agent (owner view)")
ok, prof = mcp.call("get_profile")
check(ok and "email" not in prof and "ingest_address" not in prof, "profile for keys omits email/ingest address")
ok, err = mcp.call("create_expense", commerce="x", amount=-5, category_id=by_slug["general"])
check(not ok and "422" in err, "non-positive amount rejected")

ok, restored = mcp.call("restore_expense", id=exp["id"])
check(ok and restored["id"] == exp["id"], "restore_expense")

ok, tr = mcp.call("create_transference", recipient="Juan Perez", amount=30000, category_id=by_slug["general"])
check(ok, "create_transference")
ok, tr2 = mcp.call("update_transference", id=tr["id"], amount=35000, currency="usd")
check(ok and tr2["amount"] == 35000 and tr2["currency"] == "usd", "update_transference")
ok, _ = mcp.call("delete_transference", id=tr["id"])
ok2, _ = mcp.call("restore_transference", id=tr["id"])
check(ok and ok2, "delete + restore transference")

ok, cat = mcp.call("create_category", name="Ferias", patterns=["feria"])
check(ok and cat["patterns"] == ["feria"], "create_category")
ok, rec = mcp.call("recategorize")
check(ok and rec["expenses_updated"] == 1, "recategorize moves the expense")
ok, rec_log = mcp.call("audit_log", action="category.recategorize")
check(ok and rec_log[0]["after"]["changes"][0]["id"] == exp["id"], "recategorize audit lists the moved row")
ok, upd_cat = mcp.call("update_category", id=cat["id"], name="Ferias libres")
check(ok and upd_cat["name"] == "Ferias libres", "update_category")
ok, _ = mcp.call("delete_category", id=cat["id"])
check(ok, "delete_category")

ok, err = mcp.call("update_expense", id=999999, amount=1)
check(not ok and "404" in err, "update unknown id -> tool error, not crash")
ok, err = mcp.call("create_expense", commerce="x", amount=1, category_id=999999)
check(not ok and "Category not found" in err, "invalid category -> readable error")
mcp.close()

# --- Read-only key: server-side scope enforcement ------------------------------
ro_mcp = Mcp(ro["key"])
ok, err = ro_mcp.call("create_expense", commerce="x", amount=1, category_id=by_slug["general"])
check(not ok and "write" in err and "403" in err, "read-only key: write rejected by the API (403)")
ok, _ = ro_mcp.call("list_expenses")
check(ok, "read-only key can read")
ro_mcp.close()

# --- Read-only MCP mode: write tools hidden ------------------------------------
hidden = Mcp(rw["key"], read_only=True)
names = set(hidden.tools())
check(len(names) == 8 and "delete_expense" not in names, f"FINITUM_READ_ONLY hides write tools ({len(names)} left)")
try:
    ok, _ = hidden.call("delete_expense", id=exp["id"])
    refused = not ok
except RuntimeError:
    refused = True  # protocol-level "tool not found"
check(refused, "FINITUM_READ_ONLY: a hidden write tool cannot be called either")
_, still_there = hidden.call("get_expense", id=exp["id"])
check(still_there["id"] == exp["id"], "expense untouched after the refused call")
hidden.close()

# --- Revocation is immediate -------------------------------------------------
check(http("DELETE", f"/api-keys/{rw['id']}")[0] == 200, "browser revokes the key")
revoked = Mcp(rw["key"])
ok, err = revoked.call("list_expenses")
check(not ok and "401" in err, "revoked key -> 401 through MCP")
revoked.close()

status, entries = http("GET", "/audit?limit=200")
check(status == 200 and entries[0]["action"] == "api_key.revoke" and entries[0]["actor_type"] == "session",
      "revocation audited as a browser action")
print(f"\nALL {checks} CHECKS PASSED  (user={user})")
