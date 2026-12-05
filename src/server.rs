//! The MCP tools. Each one maps to a single Finitum API call; the API enforces
//! the key's scopes and records every write in the user's audit log.

use rmcp::{
    ErrorData as McpError, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    schemars, tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::client::{ApiError, FinitumClient};

/// Tools that change data. Hidden when the server runs read-only.
pub const WRITE_TOOLS: &[&str] = &[
    "create_expense",
    "update_expense",
    "delete_expense",
    "restore_expense",
    "create_transference",
    "update_transference",
    "delete_transference",
    "restore_transference",
    "create_category",
    "update_category",
    "reset_category",
    "delete_category",
    "recategorize",
];

#[derive(Clone)]
pub struct FinitumServer {
    client: FinitumClient,
    // Pruned of write tools in read-only mode; used for both listing and calls.
    tool_router: ToolRouter<FinitumServer>,
}

// === Arguments ===============================================================

fn default_limit() -> u32 {
    50
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Currency {
    Clp,
    Usd,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListTransactionsArgs {
    /// Only transactions on or after this date/time (ISO 8601, e.g. 2026-11-01 or 2026-11-01T00:00:00).
    #[serde(default)]
    pub since: Option<String>,
    /// Only transactions strictly before this date/time (ISO 8601). Use the first day of the next period.
    #[serde(default)]
    pub until: Option<String>,
    /// Only this category id (see list_categories).
    #[serde(default)]
    pub category_id: Option<i64>,
    /// Case-insensitive text matched against the commerce (expenses) or recipient (transferences).
    #[serde(default)]
    pub query: Option<String>,
    /// Max results, 1-500 (default 50). Newest first.
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Skip this many results, for paging (default 0).
    #[serde(default)]
    pub offset: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct IdArgs {
    /// The record id.
    pub id: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SummaryArgs {
    /// Start of the range, inclusive (ISO 8601). Omit for all time.
    #[serde(default)]
    pub since: Option<String>,
    /// End of the range, exclusive (ISO 8601). Omit for no upper bound.
    #[serde(default)]
    pub until: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AuditArgs {
    /// Max entries, 1-500 (default 50). Newest first.
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Skip this many entries, for paging (default 0).
    #[serde(default)]
    pub offset: u32,
    /// Only this action, e.g. "expense.update", "expense.delete", "category.recategorize".
    #[serde(default)]
    pub action: Option<String>,
    /// Only this kind of record: expense, transference, category, api_key or user.
    #[serde(default)]
    pub entity_type: Option<String>,
    /// Only entries about this record id.
    #[serde(default)]
    pub entity_id: Option<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateExpenseArgs {
    /// Where the money went (merchant / shop name).
    pub commerce: String,
    /// Positive amount, in `currency` units.
    pub amount: f64,
    /// "clp" (default) or "usd".
    #[serde(default)]
    pub currency: Option<Currency>,
    /// Category id (see list_categories).
    pub category_id: i64,
    /// When it happened (ISO 8601). Defaults to now.
    #[serde(default)]
    pub date: Option<String>,
    /// Free-text note.
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateExpenseArgs {
    /// The expense id.
    pub id: i64,
    /// New merchant / shop name.
    #[serde(default)]
    pub commerce: Option<String>,
    /// New amount.
    #[serde(default)]
    pub amount: Option<f64>,
    /// New currency.
    #[serde(default)]
    pub currency: Option<Currency>,
    /// New category id.
    #[serde(default)]
    pub category_id: Option<i64>,
    /// New date (ISO 8601).
    #[serde(default)]
    pub date: Option<String>,
    /// New note.
    #[serde(default)]
    pub description: Option<String>,
    /// Set true to remove the note.
    #[serde(default)]
    pub clear_description: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateTransferenceArgs {
    /// Who received the money.
    pub recipient: String,
    /// Positive amount, in `currency` units.
    pub amount: f64,
    /// "clp" (default) or "usd".
    #[serde(default)]
    pub currency: Option<Currency>,
    /// Category id (see list_categories).
    pub category_id: i64,
    /// When it happened (ISO 8601). Defaults to now.
    #[serde(default)]
    pub date: Option<String>,
    /// Free-text note.
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateTransferenceArgs {
    /// The transference id.
    pub id: i64,
    /// New recipient.
    #[serde(default)]
    pub recipient: Option<String>,
    /// New amount.
    #[serde(default)]
    pub amount: Option<f64>,
    /// New currency.
    #[serde(default)]
    pub currency: Option<Currency>,
    /// New category id.
    #[serde(default)]
    pub category_id: Option<i64>,
    /// New date (ISO 8601).
    #[serde(default)]
    pub date: Option<String>,
    /// New note.
    #[serde(default)]
    pub description: Option<String>,
    /// Set true to remove the note.
    #[serde(default)]
    pub clear_description: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateCategoryArgs {
    /// Display name, unique among the user's categories.
    pub name: String,
    /// Keywords: a transaction whose commerce/recipient contains one is put in this category.
    #[serde(default)]
    pub patterns: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateCategoryArgs {
    /// The category id.
    pub id: i64,
    /// New display name. Renaming a built-in category only affects this user.
    #[serde(default)]
    pub name: Option<String>,
    /// Replaces the whole keyword list. Include the existing keywords you want to keep.
    #[serde(default)]
    pub patterns: Option<Vec<String>>,
}

// === Helpers =================================================================

fn ok(value: Value) -> Result<CallToolResult, McpError> {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    Ok(CallToolResult::success(vec![Content::text(text)]))
}

/// API failures go back to the agent as tool errors (not protocol errors), so
/// it can read the reason and adjust.
fn respond(result: Result<Value, ApiError>) -> Result<CallToolResult, McpError> {
    match result {
        Ok(value) => ok(value),
        Err(err) => Ok(CallToolResult::error(vec![Content::text(err.to_string())])),
    }
}

fn list_query(args: &ListTransactionsArgs) -> Vec<(&'static str, String)> {
    let mut query = vec![
        ("limit", args.limit.clamp(1, 500).to_string()),
        ("offset", args.offset.to_string()),
    ];
    if let Some(v) = &args.since {
        query.push(("since", v.clone()));
    }
    if let Some(v) = &args.until {
        query.push(("until", v.clone()));
    }
    if let Some(v) = args.category_id {
        query.push(("category_id", v.to_string()));
    }
    if let Some(v) = &args.query {
        query.push(("q", v.clone()));
    }
    query
}

/// Build a PATCH body holding only the fields the caller set.
fn patch_body(fields: &[(&str, Option<Value>)], clear_description: bool) -> Value {
    let mut body = Map::new();
    for (key, value) in fields {
        if let Some(value) = value {
            body.insert((*key).to_string(), value.clone());
        }
    }
    if clear_description {
        body.insert("description".into(), Value::Null);
    }
    Value::Object(body)
}

fn opt<T: Serialize>(value: &Option<T>) -> Option<Value> {
    value.as_ref().map(|v| json!(v))
}

fn create_body(fields: &[(&str, Option<Value>)]) -> Value {
    patch_body(fields, false)
}

// === Tools ===================================================================

#[tool_router]
impl FinitumServer {
    pub fn new(client: FinitumClient) -> Self {
        let mut tool_router = Self::tool_router();
        if client.read_only() {
            for name in WRITE_TOOLS {
                tool_router.remove_route(name);
            }
        }
        Self {
            client,
            tool_router,
        }
    }

    // --- Read ---------------------------------------------------------------

    #[tool(
        description = "The Finitum account this key belongs to: username, bank, forwarding status.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_profile(&self) -> Result<CallToolResult, McpError> {
        respond(self.client.get("me", &[]).await)
    }

    #[tool(
        description = "All categories the user can assign (built-in and their own), with ids, names and keywords.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_categories(&self) -> Result<CallToolResult, McpError> {
        respond(self.client.get("categories", &[]).await)
    }

    #[tool(
        description = "List expenses (purchases), newest first, with optional date range, category and text filters.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_expenses(
        &self,
        Parameters(args): Parameters<ListTransactionsArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(self.client.get("expenses", &list_query(&args)).await)
    }

    #[tool(
        description = "Get one expense by id.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_expense(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(self.client.get(&format!("expenses/{}", args.id), &[]).await)
    }

    #[tool(
        description = "List transferences (money sent to people/accounts), newest first, with optional filters.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_transferences(
        &self,
        Parameters(args): Parameters<ListTransactionsArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(self.client.get("transferences", &list_query(&args)).await)
    }

    #[tool(
        description = "Get one transference by id.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_transference(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(
            self.client
                .get(&format!("transferences/{}", args.id), &[])
                .await,
        )
    }

    #[tool(
        description = "Totals and counts per category and currency over a date range, for expenses and \
                       transferences. Use this instead of summing list results yourself.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn spending_summary(
        &self,
        Parameters(args): Parameters<SummaryArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut query = Vec::new();
        if let Some(v) = args.since {
            query.push(("since", v));
        }
        if let Some(v) = args.until {
            query.push(("until", v));
        }
        respond(self.client.get("summary", &query).await)
    }

    #[tool(
        description = "The audit log: every change made to the data (by the user or an API key) with before/after \
                       values. Use it to review what changed or to find the id of a deleted record to restore.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn audit_log(
        &self,
        Parameters(args): Parameters<AuditArgs>,
    ) -> Result<CallToolResult, McpError> {
        let mut query = vec![
            ("limit", args.limit.clamp(1, 500).to_string()),
            ("offset", args.offset.to_string()),
        ];
        if let Some(v) = args.action {
            query.push(("action", v));
        }
        if let Some(v) = args.entity_type {
            query.push(("entity_type", v));
        }
        if let Some(v) = args.entity_id {
            query.push(("entity_id", v.to_string()));
        }
        respond(self.client.get("audit", &query).await)
    }

    // --- Write: expenses ------------------------------------------------------

    #[tool(
        description = "Record an expense by hand (e.g. a cash purchase). Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_expense(
        &self,
        Parameters(a): Parameters<CreateExpenseArgs>,
    ) -> Result<CallToolResult, McpError> {
        let body = create_body(&[
            ("commerce", Some(json!(a.commerce))),
            ("amount", Some(json!(a.amount))),
            ("currency", opt(&a.currency)),
            ("category_id", Some(json!(a.category_id))),
            ("date", opt(&a.date)),
            ("description", opt(&a.description)),
        ]);
        respond(self.client.post("expenses", Some(body)).await)
    }

    #[tool(
        description = "Change fields of an expense (e.g. recategorize it). Only the fields you pass change. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn update_expense(
        &self,
        Parameters(a): Parameters<UpdateExpenseArgs>,
    ) -> Result<CallToolResult, McpError> {
        let body = patch_body(
            &[
                ("commerce", opt(&a.commerce)),
                ("amount", opt(&a.amount)),
                ("currency", opt(&a.currency)),
                ("category_id", opt(&a.category_id)),
                ("date", opt(&a.date)),
                ("description", opt(&a.description)),
            ],
            a.clear_description,
        );
        respond(self.client.patch(&format!("expenses/{}", a.id), body).await)
    }

    #[tool(
        description = "Delete an expense. It is a soft delete: it disappears from lists and totals and can be \
                       brought back with restore_expense. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn delete_expense(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(self.client.delete(&format!("expenses/{}", args.id)).await)
    }

    #[tool(
        description = "Undo the deletion of an expense. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn restore_expense(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(
            self.client
                .post(&format!("expenses/{}/restore", args.id), None)
                .await,
        )
    }

    // --- Write: transferences -------------------------------------------------

    #[tool(
        description = "Record a transference by hand. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_transference(
        &self,
        Parameters(a): Parameters<CreateTransferenceArgs>,
    ) -> Result<CallToolResult, McpError> {
        let body = create_body(&[
            ("recipient", Some(json!(a.recipient))),
            ("amount", Some(json!(a.amount))),
            ("currency", opt(&a.currency)),
            ("category_id", Some(json!(a.category_id))),
            ("date", opt(&a.date)),
            ("description", opt(&a.description)),
        ]);
        respond(self.client.post("transferences", Some(body)).await)
    }

    #[tool(
        description = "Change fields of a transference. Only the fields you pass change. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn update_transference(
        &self,
        Parameters(a): Parameters<UpdateTransferenceArgs>,
    ) -> Result<CallToolResult, McpError> {
        let body = patch_body(
            &[
                ("recipient", opt(&a.recipient)),
                ("amount", opt(&a.amount)),
                ("currency", opt(&a.currency)),
                ("category_id", opt(&a.category_id)),
                ("date", opt(&a.date)),
                ("description", opt(&a.description)),
            ],
            a.clear_description,
        );
        respond(
            self.client
                .patch(&format!("transferences/{}", a.id), body)
                .await,
        )
    }

    #[tool(
        description = "Delete a transference (soft delete, restorable with restore_transference). Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn delete_transference(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(
            self.client
                .delete(&format!("transferences/{}", args.id))
                .await,
        )
    }

    #[tool(
        description = "Undo the deletion of a transference. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn restore_transference(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(
            self.client
                .post(&format!("transferences/{}/restore", args.id), None)
                .await,
        )
    }

    // --- Write: categories ----------------------------------------------------

    #[tool(
        description = "Create a custom category with optional keywords. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_category(
        &self,
        Parameters(a): Parameters<CreateCategoryArgs>,
    ) -> Result<CallToolResult, McpError> {
        let body = json!({"name": a.name, "patterns": a.patterns});
        respond(self.client.post("categories", Some(body)).await)
    }

    #[tool(
        description = "Rename a category and/or replace its keyword list. Edits to built-in categories are private \
                       to this user. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn update_category(
        &self,
        Parameters(a): Parameters<UpdateCategoryArgs>,
    ) -> Result<CallToolResult, McpError> {
        let body = patch_body(
            &[("name", opt(&a.name)), ("patterns", opt(&a.patterns))],
            false,
        );
        respond(
            self.client
                .patch(&format!("categories/{}", a.id), body)
                .await,
        )
    }

    #[tool(
        description = "Reset a built-in category to its default name and keywords. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn reset_category(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(
            self.client
                .post(&format!("categories/{}/reset", args.id), None)
                .await,
        )
    }

    #[tool(
        description = "Delete a custom category; its transactions move to the general category. Audited.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn delete_category(
        &self,
        Parameters(args): Parameters<IdArgs>,
    ) -> Result<CallToolResult, McpError> {
        respond(self.client.delete(&format!("categories/{}", args.id)).await)
    }

    #[tool(
        description = "Re-apply the current category keywords to all stored transactions. Unmatched ones keep \
                       their category. The audit entry lists every row moved.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn recategorize(&self) -> Result<CallToolResult, McpError> {
        respond(self.client.post("categories/recategorize", None).await)
    }
}

// `router = self.tool_router`: the default builds a fresh, unpruned router on
// every request, which would ignore read-only mode.
#[tool_handler(router = self.tool_router)]
impl ServerHandler for FinitumServer {
    fn get_info(&self) -> ServerInfo {
        let mut info = ServerInfo::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.server_info = Implementation::from_build_env();
        let mode = if self.client.read_only() {
            "This server is read-only."
        } else {
            "Writes need a key with the write scope; each one is recorded in the user's audit log, and deletes are \
             soft (restorable)."
        };
        info.instructions = Some(format!(
            "Finitum personal finance data: expenses (purchases), transferences (money sent), categories, \
             per-category totals and the audit log. Amounts are in the transaction's currency (clp or usd); never \
             add amounts across currencies. Dates are ISO 8601; `until` is exclusive. Look up category ids with \
             list_categories before assigning one. {mode}"
        ));
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn server(read_only: bool) -> FinitumServer {
        let config = Config::new("https://finitum.example/api", "fin_abc_def", read_only).unwrap();
        FinitumServer::new(FinitumClient::new(config).unwrap())
    }

    fn tool_names(server: &FinitumServer) -> Vec<String> {
        server
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect()
    }

    #[test]
    fn read_only_mode_hides_every_write_tool() {
        let names = tool_names(&server(true));
        for tool in WRITE_TOOLS {
            assert!(
                !names.contains(&tool.to_string()),
                "{tool} should be hidden"
            );
        }
        assert!(names.contains(&"list_expenses".to_string()));
        assert!(names.contains(&"audit_log".to_string()));
    }

    #[test]
    fn write_tool_list_matches_the_registered_tools() {
        let all = tool_names(&server(false));
        for tool in WRITE_TOOLS {
            assert!(
                all.contains(&tool.to_string()),
                "{tool} is not a registered tool"
            );
        }
        // Everything not listed as a write tool must be annotated read-only.
        for tool in server(false).tool_router.list_all() {
            let read_only = tool
                .annotations
                .as_ref()
                .and_then(|a| a.read_only_hint)
                .unwrap_or(false);
            assert_eq!(
                read_only,
                !WRITE_TOOLS.contains(&tool.name.as_ref()),
                "annotation of {}",
                tool.name
            );
        }
    }

    #[test]
    fn deletes_are_flagged_destructive() {
        for tool in server(false).tool_router.list_all() {
            if tool.name.starts_with("delete_") {
                assert_eq!(
                    tool.annotations.and_then(|a| a.destructive_hint),
                    Some(true),
                    "{}",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn patch_body_only_carries_set_fields() {
        let body = patch_body(&[("amount", Some(json!(10.0))), ("commerce", None)], false);
        assert_eq!(body, json!({"amount": 10.0}));
        let cleared = patch_body(&[("description", None)], true);
        assert_eq!(cleared, json!({"description": null}));
    }

    #[test]
    fn list_query_clamps_the_limit_and_maps_query_to_q() {
        let args: ListTransactionsArgs = serde_json::from_value(
            json!({"limit": 10_000, "query": "market", "since": "2026-11-01"}),
        )
        .unwrap();
        let query = list_query(&args);
        assert!(query.contains(&("limit", "500".to_string())));
        assert!(query.contains(&("q", "market".to_string())));
        assert!(query.contains(&("since", "2026-11-01".to_string())));
    }

    #[test]
    fn currency_serializes_lowercase() {
        assert_eq!(json!(Currency::Usd), json!("usd"));
    }
}
