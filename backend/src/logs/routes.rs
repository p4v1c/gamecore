use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    App,
    foundation::{
        Error,
        errors::Result,
        log_files::{self, Usage, one_line},
        logs,
    },
    server::JsonBody,
};

/// Some hundred files at most.
const LIMIT: Duration = Duration::from_secs(20);
/// Letters. An error with its trace fits, a page of data does not.
const LONGEST_MESSAGE: usize = 2000;
const LONGEST_SOURCE: usize = 300;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/logs", get(get_usage).delete(delete_logs))
        .route("/api/logs/ui", post(post_error))
}

async fn get_usage(State(app): State<App>) -> Result<Json<Usage>> {
    let logs = app.paths.logs();
    let usage = move || Ok::<_, Error>(log_files::usage(&logs));
    Ok(Json(app.workers.run("logs", LIMIT, usage).await?))
}

async fn delete_logs(State(app): State<App>) -> Result<Json<Value>> {
    let logs = app.paths.logs();
    let purge = move || Ok::<_, Error>(logs::purge(&logs));
    let freed = app.workers.run("logs", LIMIT, purge).await?;
    Ok(Json(json!({"ok": true, "freed": freed})))
}

#[derive(Deserialize)]
struct Report {
    message: String,
    #[serde(default)]
    source: String,
}

/// An error the interface caught. Nobody looks at the console of a TV.
async fn post_error(JsonBody(report): JsonBody<Report>) -> Result<Json<Value>> {
    let is_long = |text: &str, most: usize| text.chars().nth(most).is_some();
    if is_long(&report.message, LONGEST_MESSAGE) || is_long(&report.source, LONGEST_SOURCE) {
        return Err(Error::invalid("The report is too long."));
    }
    log::error!(target: logs::UI, "{}", line(&report));
    Ok(Json(json!({"ok": true})))
}

fn line(report: &Report) -> String {
    let message = one_line(&report.message);
    if report.source.is_empty() { message } else { format!("{message} ({})", one_line(&report.source)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec 01 R51
    #[test]
    fn a_report_is_one_line_whatever_it_holds() {
        let report = |message: &str, source: &str| Report { message: message.into(), source: source.into() };
        assert_eq!(line(&report("it fell", "")), "it fell");
        let forged = report("it fell\n2026-12-24 ERROR all is lost", "home.js\r\n");
        assert_eq!(line(&forged), r"it fell\n2026-12-24 ERROR all is lost (home.js\r\n)");
    }
}
