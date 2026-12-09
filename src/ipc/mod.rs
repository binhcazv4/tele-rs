use crate::{Result, core::Config};
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

pub trait Telegram {
    fn call(&mut self, request: Value) -> Result<Value>;
}

pub struct Worker {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    request: u64,
}

#[derive(Debug)]
pub struct Rejection {
    pub code: String,
    pub seconds: Option<u64>,
}
impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Telegram: {}", self.code)?;
        if let Some(seconds) = self.seconds {
            write!(f, " ({seconds} giây)")?;
        }
        Ok(())
    }
}
impl std::error::Error for Rejection {}

fn installed(relative: &str) -> Option<PathBuf> {
    env::current_exe()
        .ok()?
        .parent()
        .map(|p| p.join(relative))
        .filter(|p| p.is_file())
}

impl Worker {
    pub fn start(root: &Path, config: &Config) -> Result<Self> {
        let script = env::var_os("TGMANAGER_WORKER")
            .map(PathBuf::from)
            .or_else(|| installed("worker/telegram_worker.py"))
            .unwrap_or_else(|| PathBuf::from("worker/telegram_worker.py"));
        let packaged = if cfg!(windows) {
            "runtime/python.exe"
        } else {
            "runtime/bin/python3"
        };
        let python = env::var_os("TGMANAGER_PYTHON")
            .map(PathBuf::from)
            .or_else(|| installed(packaged))
            .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "python" } else { "python3" }));
        let mut cmd = Command::new(python);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .arg("-I")
            .arg("-u")
            .arg(script)
            .env("TG_WORKER_DATA", std::fs::canonicalize(root)?)
            .env(
                "TG_API_ID",
                env::var("TG_API_ID").unwrap_or_else(|_| config.telegram.api_id.to_string()),
            )
            .env(
                "TG_API_HASH",
                env::var_os("TG_API_HASH").unwrap_or_default(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self {
            input: child.stdin.take().ok_or("IPC stdin")?,
            output: BufReader::new(child.stdout.take().ok_or("IPC stdout")?),
            child,
            request: 0,
        })
    }
}
impl Telegram for Worker {
    fn call(&mut self, mut request: Value) -> Result<Value> {
        self.request += 1;
        request["request_id"] = json!(self.request);
        serde_json::to_writer(&mut self.input, &request)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        let mut response = String::new();
        if self.output.read_line(&mut response)? == 0 {
            return Err("Worker đã ngắt kết nối".into());
        }
        let value: Value =
            serde_json::from_str(&response).map_err(|_| "Phản hồi IPC không hợp lệ")?;
        if value["request_id"].as_u64() != Some(self.request) {
            return Err("Sai request_id trong IPC".into());
        }
        if value["ok"] == true {
            return Ok(value["data"].clone());
        }
        Err(Box::new(Rejection {
            code: value["code"].as_str().unwrap_or("unknown").to_owned(),
            seconds: value["seconds"].as_u64(),
        }))
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.input.write_all(b"{\"op\":\"shutdown\"}\n");
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
        while std::time::Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
