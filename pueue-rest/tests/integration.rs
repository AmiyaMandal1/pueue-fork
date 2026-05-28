use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use assert_cmd::cargo::cargo_bin;
use pueue_lib::Settings;
use pueue_rest::{AppState, build_router};
use reqwest::StatusCode;
use serde_json::Value;
use tempfile::TempDir;
use tokio::{net::TcpListener, task::JoinHandle, time::sleep};

struct TestEnv {
    _tempdir: TempDir,
    config_path: PathBuf,
    daemon: Child,
    rest_addr: SocketAddr,
    server_task: JoinHandle<()>,
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        self.server_task.abort();
    }
}

async fn boot() -> TestEnv {
    let tempdir = tempfile::Builder::new().prefix("pueue-rest-").tempdir().unwrap();
    let dir = tempdir.path().to_path_buf();
    std::fs::create_dir_all(dir.join("certs")).unwrap();
    let config_path = dir.join("pueue.yml");

    // Write minimal config. unix_socket_path lives inside tempdir to avoid clashes.
    let yaml = format!(
        r#"shared:
  pueue_directory: "{dir}"
  runtime_directory: "{dir}"
  alias_file: "{dir}/pueue_aliases.yml"
  shared_secret_path: "{dir}/secret"
  use_unix_socket: true
  unix_socket_path: "{dir}/pueue.sock"
  pid_path: "{dir}/pueue.pid"
  host: "127.0.0.1"
  port: "0"
  daemon_cert: "{dir}/certs/daemon.cert"
  daemon_key: "{dir}/certs/daemon.key"
client:
  status_datetime_format: "%Y-%m-%d %H:%M:%S"
  edit_mode: files
  show_confirmation_questions: false
daemon:
  callback_log_lines: 15
  shell_command: ["bash", "-c", "{{{{ pueue_command_string }}}}"]
profiles: {{}}
"#,
        dir = dir.display()
    );
    std::fs::write(&config_path, yaml).unwrap();

    // Spawn pueued
    let daemon = Command::new(cargo_bin("pueued"))
        .arg("--config")
        .arg(&config_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to spawn pueued");

    // Wait for socket
    let socket = dir.join("pueue.sock");
    wait_for(&socket, Duration::from_secs(5)).await;

    // Settings has been finalized by daemon — load fresh
    let _settings = Settings::read(&Some(config_path.clone())).unwrap();
    let state = AppState::load_from(Some(config_path.clone())).unwrap();
    let app = build_router(state);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rest_addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    // Give the server a tick
    sleep(Duration::from_millis(100)).await;

    TestEnv {
        _tempdir: tempdir,
        config_path,
        daemon,
        rest_addr,
        server_task,
    }
}

async fn wait_for(path: &Path, max: Duration) {
    let step = Duration::from_millis(50);
    let mut waited = Duration::ZERO;
    while waited < max {
        if path.exists() {
            return;
        }
        sleep(step).await;
        waited += step;
    }
    panic!("path never appeared: {}", path.display());
}

fn url(env: &TestEnv, path: &str) -> String {
    format!("http://{}{}", env.rest_addr, path)
}

#[tokio::test]
async fn list_tasks_empty() {
    let env = boot().await;
    let resp = reqwest::get(url(&env, "/tasks")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.unwrap();
    let tasks = body.get("tasks").expect("tasks key");
    assert!(tasks.as_object().unwrap().is_empty(), "expected no tasks, got {tasks}");
    let _ = env.config_path; // silence
}

#[tokio::test]
async fn add_then_list() {
    let env = boot().await;
    let client = reqwest::Client::new();
    let add: Value = client
        .post(url(&env, "/tasks"))
        .json(&serde_json::json!({
            "command": "true",
            "path": env._tempdir.path(),
            "stashed": true
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let task_id = add.get("task_id").and_then(|v| v.as_u64()).expect("task_id");

    let list: Value = reqwest::get(url(&env, "/tasks"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tasks = list.get("tasks").unwrap().as_object().unwrap();
    assert!(tasks.contains_key(&task_id.to_string()), "expected task {task_id} in {tasks:?}");
}

#[tokio::test]
async fn add_remove_roundtrip() {
    let env = boot().await;
    let client = reqwest::Client::new();
    let add: Value = client
        .post(url(&env, "/tasks"))
        .json(&serde_json::json!({"command": "true", "path": env._tempdir.path(), "stashed": true}))
        .send().await.unwrap()
        .json().await.unwrap();
    let task_id = add["task_id"].as_u64().unwrap();

    let del = client
        .delete(url(&env, &format!("/tasks/{task_id}")))
        .send().await.unwrap();
    assert_eq!(del.status(), StatusCode::OK);

    let list: Value = reqwest::get(url(&env, "/tasks")).await.unwrap().json().await.unwrap();
    let tasks = list["tasks"].as_object().unwrap();
    assert!(!tasks.contains_key(&task_id.to_string()), "task {task_id} not removed");
}

#[tokio::test]
async fn start_stashed_task() {
    let env = boot().await;
    let client = reqwest::Client::new();
    let add: Value = client
        .post(url(&env, "/tasks"))
        .json(&serde_json::json!({"command": "true", "path": env._tempdir.path(), "stashed": true}))
        .send().await.unwrap()
        .json().await.unwrap();
    let task_id = add["task_id"].as_u64().unwrap();

    let resp = client
        .post(url(&env, &format!("/tasks/{task_id}/start")))
        .send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn restart_done_task() {
    let env = boot().await;
    let client = reqwest::Client::new();
    let add: Value = client
        .post(url(&env, "/tasks"))
        .json(&serde_json::json!({
            "command": "true",
            "path": env._tempdir.path(),
            "start_immediately": true
        }))
        .send().await.unwrap()
        .json().await.unwrap();
    let task_id = add["task_id"].as_u64().unwrap();

    // Poll until task is Done
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        let list: Value = reqwest::get(url(&env, "/tasks")).await.unwrap().json().await.unwrap();
        let t = &list["tasks"][task_id.to_string()];
        let status = t["status"].as_object().or_else(|| t["status"].as_str().map(|_| panic!()));
        if t["status"].get("Done").is_some()
            || t["status"].as_str().map(|s| s == "Done").unwrap_or(false)
        {
            break;
        }
        let _ = status;
    }

    let resp = client
        .post(url(&env, &format!("/tasks/{task_id}/restart")))
        .send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn kill_running_task() {
    let env = boot().await;
    let client = reqwest::Client::new();
    let add: Value = client
        .post(url(&env, "/tasks"))
        .json(&serde_json::json!({
            "command": "sleep 30",
            "path": env._tempdir.path(),
            "start_immediately": true
        }))
        .send().await.unwrap()
        .json().await.unwrap();
    let task_id = add["task_id"].as_u64().unwrap();

    // Wait until running
    for _ in 0..40 {
        sleep(Duration::from_millis(100)).await;
        let list: Value = reqwest::get(url(&env, "/tasks")).await.unwrap().json().await.unwrap();
        let status = &list["tasks"][task_id.to_string()]["status"];
        if status.get("Running").is_some() {
            break;
        }
    }

    let resp = client
        .post(url(&env, &format!("/tasks/{task_id}/kill")))
        .send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn add_bad_request_empty_command() {
    let env = boot().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(url(&env, "/tasks"))
        .json(&serde_json::json!({"command": "   "}))
        .send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}
