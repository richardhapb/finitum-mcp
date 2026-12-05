//! Drive the real binary over stdio, the way an agent does, against a mock API.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "fin_abc123def456_secretsecret";

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn start(url: &str, read_only: bool) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_finitum-mcp"));
        command
            .env("FINITUM_URL", url)
            .env("FINITUM_API_KEY", KEY)
            .env_remove("FINITUM_API_KEY_FILE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if read_only {
            command.env("FINITUM_READ_ONLY", "1");
        } else {
            command.env_remove("FINITUM_READ_ONLY");
        }
        let mut child = command.spawn().expect("spawn finitum-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self {
            child,
            stdin,
            stdout,
            next_id: 0,
        };
        session.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        session.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        session
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// The full JSON-RPC reply (with `result` or `error`).
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "server closed stdout"
            );
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == json!(id) {
                return reply;
            }
        }
    }

    fn tool_names(&mut self) -> Vec<String> {
        let reply = self.request("tools/list", json!({}));
        reply["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[tokio::test]
async fn read_only_mode_hides_and_blocks_write_tools() {
    let server = MockServer::start().await;
    // Any write reaching the API would be a bug.
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let url = format!("{}/api", server.uri());

    tokio::task::spawn_blocking(move || {
        let mut session = Session::start(&url, true);
        let names = session.tool_names();
        assert!(names.contains(&"list_expenses".to_string()));
        assert!(
            !names
                .iter()
                .any(|n| n.starts_with("delete_") || n.starts_with("create_")),
            "{names:?}"
        );

        let reply = session.request(
            "tools/call",
            json!({"name": "delete_expense", "arguments": {"id": 1}}),
        );
        let refused = reply.get("error").is_some() || reply["result"]["isError"] == json!(true);
        assert!(refused, "hidden tool was callable: {reply}");
    })
    .await
    .unwrap();
    // `expect(0)` above is verified when the mock server drops.
}

#[tokio::test]
async fn tool_calls_reach_the_api_with_the_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/expenses/7"))
        .and(header("authorization", format!("Bearer {KEY}").as_str()))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": 7, "commerce": "Market"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/expenses/7"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({"detail": "API key lacks the 'write' scope"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let url = format!("{}/api", server.uri());

    tokio::task::spawn_blocking(move || {
        let mut session = Session::start(&url, false);
        assert_eq!(session.tool_names().len(), 21);

        let reply = session.request(
            "tools/call",
            json!({"name": "get_expense", "arguments": {"id": 7}}),
        );
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap()["commerce"],
            "Market"
        );

        // API errors come back as tool errors the agent can read, not protocol failures.
        let reply = session.request(
            "tools/call",
            json!({"name": "delete_expense", "arguments": {"id": 7}}),
        );
        assert_eq!(reply["result"]["isError"], json!(true));
        assert!(
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("'write' scope")
        );
    })
    .await
    .unwrap();
}

#[test]
fn refuses_to_start_with_an_ambiguous_read_only_flag_or_no_url() {
    let run = |envs: &[(&str, &str)]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_finitum-mcp"));
        command
            .env_clear()
            .env("FINITUM_API_KEY", KEY)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (k, v) in envs {
            command.env(k, v);
        }
        command.output().unwrap()
    };

    // A typo must not silently mean "read/write".
    let typo = run(&[
        ("FINITUM_URL", "http://127.0.0.1:1/api"),
        ("FINITUM_READ_ONLY", "y"),
    ]);
    assert!(!typo.status.success());
    assert!(String::from_utf8_lossy(&typo.stderr).contains("FINITUM_READ_ONLY"));

    // No default host: the key only goes where the user points it.
    let no_url = run(&[]);
    assert!(!no_url.status.success());
    assert!(String::from_utf8_lossy(&no_url.stderr).contains("FINITUM_URL"));
}
