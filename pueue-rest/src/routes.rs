use std::{collections::HashMap, path::PathBuf};

use std::io::Read;

use axum::{Json, extract::{Path, Query, State}, http::StatusCode, response::IntoResponse};
use pueue_lib::{
    Request, Response,
    message::{
        AddRequest, AddedTaskResponse, KillRequest, LogRequest, RestartRequest, StartRequest,
        TaskSelection, TaskToRestart,
    },
    state::PUEUE_DEFAULT_GROUP,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{debug, info, instrument, warn};

use crate::{
    client::AppState,
    error::{AppError, AppResult},
};

#[derive(Debug, Deserialize)]
pub struct AddTaskBody {
    pub command: String,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub start_immediately: bool,
    #[serde(default)]
    pub stashed: bool,
    #[serde(default)]
    pub dependencies: Vec<usize>,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub label: Option<String>,
}

#[instrument(skip(state))]
pub async fn list_tasks(State(state): State<AppState>) -> AppResult<impl IntoResponse> {
    let mut client = state.connect().await?;
    client.send_request(Request::Status).await?;
    match client.receive_response().await? {
        Response::Status(s) => {
            debug!(task_count = s.tasks.len(), "status returned");
            Ok(Json(serde_json::to_value(&*s).map_err(|e| {
                AppError::Daemon(format!("serialize state: {e}"))
            })?))
        }
        other => Err(unexpected(other)),
    }
}

#[instrument(skip(state, body), fields(command = %body.command, group = ?body.group))]
pub async fn add_task(
    State(state): State<AppState>,
    Json(body): Json<AddTaskBody>,
) -> AppResult<impl IntoResponse> {
    if body.command.trim().is_empty() {
        warn!("rejected: empty command");
        return Err(AppError::BadRequest("command must not be empty".into()));
    }
    let path = match body.path {
        Some(p) => p,
        None => std::env::current_dir()?,
    };
    let group = body.group.unwrap_or_else(|| PUEUE_DEFAULT_GROUP.to_string());

    let req = AddRequest {
        command: body.command,
        path,
        envs: HashMap::new(),
        start_immediately: body.start_immediately,
        stashed: body.stashed,
        group,
        enqueue_at: None,
        dependencies: body.dependencies,
        priority: body.priority,
        label: body.label,
    };

    let mut client = state.connect().await?;
    client.send_request(Request::Add(req)).await?;
    match client.receive_response().await? {
        Response::AddedTask(AddedTaskResponse {
            task_id,
            enqueue_at,
            group_is_paused,
        }) => {
            info!(task_id, ?enqueue_at, group_is_paused, "task added");
            Ok((
                StatusCode::CREATED,
                Json(json!({
                    "task_id": task_id,
                    "enqueue_at": enqueue_at,
                    "group_is_paused": group_is_paused,
                })),
            ))
        }
        other => Err(unexpected(other)),
    }
}

#[instrument(skip(state))]
pub async fn remove_task(
    State(state): State<AppState>,
    Path(id): Path<usize>,
) -> AppResult<impl IntoResponse> {
    let mut client = state.connect().await?;
    client.send_request(Request::Remove(vec![id])).await?;
    let result = finalize(client.receive_response().await?);
    if result.is_ok() {
        info!(task_id = id, "task removed");
    }
    result
}

#[instrument(skip(state))]
pub async fn start_task(
    State(state): State<AppState>,
    Path(id): Path<usize>,
) -> AppResult<impl IntoResponse> {
    let mut client = state.connect().await?;
    client
        .send_request(StartRequest {
            tasks: TaskSelection::TaskIds(vec![id]),
        })
        .await?;
    let result = finalize(client.receive_response().await?);
    if result.is_ok() {
        info!(task_id = id, "task started");
    }
    result
}

#[instrument(skip(state))]
pub async fn kill_task(
    State(state): State<AppState>,
    Path(id): Path<usize>,
) -> AppResult<impl IntoResponse> {
    let mut client = state.connect().await?;
    client
        .send_request(KillRequest {
            tasks: TaskSelection::TaskIds(vec![id]),
            signal: None,
        })
        .await?;
    let result = finalize(client.receive_response().await?);
    if result.is_ok() {
        info!(task_id = id, "task killed");
    }
    result
}

#[instrument(skip(state))]
pub async fn restart_task(
    State(state): State<AppState>,
    Path(id): Path<usize>,
) -> AppResult<impl IntoResponse> {
    let mut client = state.connect().await?;
    client.send_request(Request::Status).await?;
    let task = match client.receive_response().await? {
        Response::Status(s) => s
            .tasks
            .get(&id)
            .cloned()
            .ok_or_else(|| {
                warn!(task_id = id, "task not found for restart");
                AppError::BadRequest(format!("no task {id}"))
            })?,
        other => return Err(unexpected(other)),
    };

    let req = RestartRequest {
        tasks: vec![TaskToRestart {
            task_id: id,
            original_command: task.original_command,
            path: task.path,
            label: task.label,
            priority: task.priority,
        }],
        stashed: false,
        start_immediately: false,
    };

    let mut client = state.connect().await?;
    client.send_request(req).await?;
    let result = finalize(client.receive_response().await?);
    if result.is_ok() {
        info!(task_id = id, "task restarted");
    }
    result
}

#[derive(Debug, Deserialize, Default)]
pub struct LogQuery {
    #[serde(default)]
    pub lines: Option<usize>,
}

#[instrument(skip(state))]
pub async fn task_log(
    State(state): State<AppState>,
    Path(id): Path<usize>,
    Query(q): Query<LogQuery>,
) -> AppResult<impl IntoResponse> {
    let mut client = state.connect().await?;
    client
        .send_request(LogRequest {
            tasks: TaskSelection::TaskIds(vec![id]),
            send_logs: true,
            lines: q.lines,
        })
        .await?;
    match client.receive_response().await? {
        Response::Log(mut map) => {
            let entry = map.remove(&id).ok_or_else(|| {
                warn!(task_id = id, "task log not found");
                AppError::BadRequest(format!("no task {id}"))
            })?;
            let output = match entry.output {
                Some(bytes) => {
                    let mut decoder = snap::read::FrameDecoder::new(&bytes[..]);
                    let mut s = String::new();
                    decoder.read_to_string(&mut s).map_err(|e| {
                        AppError::Daemon(format!("decompress log: {e}"))
                    })?;
                    s
                }
                None => String::new(),
            };
            debug!(task_id = id, bytes = output.len(), complete = entry.output_complete, "log returned");
            Ok(Json(json!({
                "task_id": id,
                "output": output,
                "complete": entry.output_complete,
            })))
        }
        other => Err(unexpected(other)),
    }
}

fn finalize(resp: Response) -> AppResult<(StatusCode, Json<Value>)> {
    match resp {
        Response::Success(text) => {
            debug!(message = %text, "daemon success");
            Ok((StatusCode::OK, Json(json!({"ok": true, "message": text}))))
        }
        Response::Failure(text) => {
            warn!(message = %text, "daemon failure");
            Err(AppError::Daemon(text))
        }
        Response::Close => Ok((StatusCode::OK, Json(json!({"ok": true})))),
        other => Err(unexpected(other)),
    }
}

fn unexpected(resp: Response) -> AppError {
    warn!(?resp, "unexpected daemon response variant");
    AppError::Daemon(format!("unexpected response variant: {resp:?}"))
}
