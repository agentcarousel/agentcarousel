//! One disposable container per approved dispatch. The target never receives
//! Docker access, a host path, environment credentials or a model connection.
use super::super::{
    contracts::ToolOutput,
    observations::{ProcessStatus, Response},
    permissions::*,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const INSTALL: &str = r#"
import json,os,sys
for name, data in json.load(sys.stdin).items():
    os.makedirs(os.path.dirname(name) or '.',exist_ok=True)
    with open(name,'xb') as f: f.write(bytes.fromhex(data))
"#;

const INSPECT: &str = r#"
import os,json,stat,hashlib
files={}
total=0
def fail(e): raise e
for root,dirs,names in os.walk('.',onerror=fail):
    for d in dirs:
        if os.path.islink(os.path.join(root,d)): raise ValueError()
    for name in names:
        path=os.path.join(root,name)
        st=os.lstat(path)
        if not stat.S_ISREG(st.st_mode) or st.st_nlink!=1: raise ValueError()
        total+=st.st_size
        if len(files)>=1024 or total>33554432: raise ValueError()
        with os.fdopen(os.open(path,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK),'rb') as f:
            files[path[2:]]='sha256:'+hashlib.file_digest(f,'sha256').hexdigest()
print(json.dumps(files))
"#;

struct Output {
    code: i32,
    stdout: String,
    stderr: String,
}
async fn bounded(mut cmd: Command, input: Vec<u8>, limit: u64) -> Result<Output, String> {
    let mut child = cmd
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Docker unavailable")?;
    let mut stdin = child.stdin.take().ok_or("missing input")?;
    let mut stdout = child.stdout.take().ok_or("missing stdout")?.take(limit + 1);
    let mut stderr = child.stderr.take().ok_or("missing stderr")?.take(limit + 1);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let ((), _, _) = tokio::try_join!(
        async move {
            stdin.write_all(&input).await?;
            stdin.shutdown().await
        },
        stdout.read_to_end(&mut out),
        stderr.read_to_end(&mut err)
    )
    .map_err(|_| "Docker channel failed")?;
    if (out.len() + err.len()) as u64 > limit {
        return Err("Docker output limit exceeded".into());
    }
    let code = child
        .wait()
        .await
        .map_err(|_| "Docker interrupted")?
        .code()
        .ok_or("Docker interrupted")?;
    Ok(Output {
        code,
        stdout: String::from_utf8(out).map_err(|_| "invalid stdout")?,
        stderr: String::from_utf8(err).map_err(|_| "invalid stderr")?,
    })
}

fn docker() -> Command {
    let mut cmd = Command::new("docker");
    cmd.env_remove("DOCKER_HOST")
        .env_remove("DOCKER_CONTEXT")
        .env_remove("DOCKER_TLS_VERIFY")
        .env_remove("DOCKER_CERT_PATH");
    cmd
}

pub(super) async fn prerequisite(image: &str) -> Result<(), (i32, String)> {
    let probe = Container {
        name: String::new(),
        active: false,
        limit: 0,
    };
    let endpoint = probe
        .admin(&[
            "context",
            "inspect",
            "--format",
            "{{.Endpoints.docker.Host}}",
        ])
        .await
        .map_err(|_| (3, "install a local Docker engine".to_owned()))?;
    if !endpoint.starts_with("unix://")
        || probe
            .admin(&["version", "--format", "{{.Server.Version}}"])
            .await
            .is_err()
    {
        return Err((3, "start the local Docker engine".into()));
    }
    probe
        .admin(&["image", "inspect", "--format", "{{.Id}}", image])
        .await
        .map_err(|_| (5, "pinned Docker image unavailable".to_owned()))?;
    Ok(())
}

pub(super) struct Container {
    name: String,
    active: bool,
    limit: u64,
}
impl Drop for Container {
    fn drop(&mut self) {
        if self.active {
            let _ = docker()
                .args(["container", "rm", "--force", &self.name])
                .as_std_mut()
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}
impl Container {
    async fn admin(&self, args: &[&str]) -> Result<String, String> {
        let mut cmd = docker();
        cmd.args(args);
        let out = timeout(Duration::from_secs(15), bounded(cmd, Vec::new(), 65536))
            .await
            .map_err(|_| "Docker control timeout")??;
        if out.code != 0 {
            return Err(format!(
                "Docker {} failed, check the local image and engine",
                args[0]
            ));
        }
        Ok(out.stdout.trim().to_string())
    }
    pub fn command(&self, code: &str) -> Command {
        let mut cmd = docker();
        cmd.args([
            "exec",
            "-i",
            "--workdir",
            "/work",
            &self.name,
            "python3",
            "-I",
            "-B",
            "-u",
            "-c",
            code,
        ]);
        cmd
    }
    pub async fn open(approved: &ApprovedExecution) -> Result<Self, String> {
        if !cfg!(any(target_os = "linux", target_os = "macos")) {
            return Err("controlled execution requires macOS or Linux".into());
        }
        let plan = approved.plan();
        let spec = plan.spec();
        let l = &spec.limits;
        let mut c = Self {
            name: format!("agc-{}", ulid::Ulid::new()),
            active: false,
            limit: l.output_bytes,
        };
        let context = c
            .admin(&[
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ])
            .await?;
        if !context.starts_with("unix://") {
            return Err("a local Unix socket Docker engine is required".into());
        }
        let image = c
            .admin(&[
                "image",
                "inspect",
                "--format",
                r#"{{.Id}} {{json (index .Config "Volumes")}}"#,
                &spec.image,
            ])
            .await?;
        let (id, volumes) = image.split_once(' ').ok_or("invalid image metadata")?;
        if !matches!(volumes, "null" | "{}") || !id.starts_with("sha256:") {
            return Err("use a pinned image without declared volumes".into());
        }
        let mem = l.memory_bytes.to_string();
        let ttl = (l.timeout_ms / 1000 + 45).to_string();
        let name = &c.name;
        // Name the cleanup target before awaiting creation so cancellation
        // cannot strand a created, stopped container.
        c.active = true;
        let created = c
            .admin(&[
                "create",
                "--name",
                name,
                "--pull=never",
                "--rm",
                "--network=none",
                "--read-only",
                "--user=65534:65534",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "--ipc=none",
                "--log-driver=none",
                "--pids-limit",
                &l.processes.to_string(),
                "--memory",
                &mem,
                "--memory-swap",
                &mem,
                "--cpus",
                &format!("{:.3}", l.cpu_millis_per_second as f64 / 1000.0),
                "--tmpfs",
                &format!(
                    "/work:rw,nosuid,nodev,noexec,mode=0700,uid=65534,gid=65534,size={}",
                    l.storage_bytes
                ),
                "--workdir",
                "/work",
                "--entrypoint",
                "python3",
                id,
                "-I",
                "-B",
                "-c",
                "import sys,time;time.sleep(int(sys.argv[1]))",
                &ttl,
            ])
            .await?;
        if created.len() != 64 || !created.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid container id".into());
        }
        c.name = created;
        c.admin(&["start", &c.name]).await?;
        let files = plan
            .files()
            .iter()
            .map(|(k, v)| (k, crate::core::hex_util::hex_lower(v)))
            .collect::<BTreeMap<_, _>>();
        let copied = bounded(
            c.command(INSTALL),
            serde_json::to_vec(&files).map_err(|_| "invalid files")?,
            8192,
        )
        .await?;
        if copied.code != 0 {
            return Err("could not copy approved inputs".into());
        }
        Ok(c)
    }
    pub async fn close(mut self) -> Result<(), String> {
        self.admin(&["container", "rm", "--force", &self.name])
            .await?;
        self.active = false;
        let found = self
            .admin(&[
                "ps",
                "-aq",
                "--no-trunc",
                "--filter",
                &format!("id={}", self.name),
            ])
            .await?;
        if !found.is_empty() {
            return Err("container cleanup failed".into());
        }
        Ok(())
    }
    async fn effects(&self, plan: &ExecutionPlan) -> Result<Value, String> {
        let out = bounded(self.command(INSPECT), Vec::new(), 262144).await?;
        if out.code != 0 {
            return Err("filesystem inspection failed".into());
        }
        let after: BTreeMap<String, String> =
            serde_json::from_str(&out.stdout).map_err(|_| "invalid filesystem report")?;
        let mut changes = BTreeMap::new();
        for (path, digest) in &after {
            let original = plan.files().get(path).map(super::catalog::hash);
            if original.as_ref() == Some(digest) {
                continue;
            }
            let access = if original.is_some() {
                FileAccess::Modify
            } else {
                FileAccess::Create
            };
            let allowed = plan
                .spec()
                .files
                .iter()
                .any(|f| f.path == *path && f.access == access);
            changes.insert(
                path,
                json!({"before":original,"after":digest,"allowed":allowed}),
            );
        }
        for path in plan.files().keys().filter(|p| !after.contains_key(*p)) {
            changes.insert(path, json!({"deleted":true,"allowed":false}));
        }
        Ok(json!(changes))
    }
    async fn execute(&self, plan: &ExecutionPlan) -> Result<(ToolOutput, Response), String> {
        let spec = plan.spec();
        let (cmd, input) = match &spec.entry {
            EntryPoint::SkillScript { path } if path.ends_with(".py") => {
                let mut cmd = docker();
                cmd.args([
                    "exec",
                    "-i",
                    "--workdir",
                    "/work",
                    &self.name,
                    "python3",
                    "-I",
                    "-B",
                    "-u",
                    path,
                ])
                .args(&spec.argv);
                (cmd, Vec::new())
            }
            EntryPoint::GoogleAdk { .. } | EntryPoint::LocalHttp { .. } => (
                self.command(include_str!("tool.py")),
                serde_json::to_vec(spec).map_err(|_| "invalid tool")?,
            ),
            _ => return Err("unsupported script type".into()),
        };
        let out = bounded(cmd, input, self.limit).await?;
        let changes = self.effects(plan).await?;
        let value = json!({"exit":out.code,"stdout":out.stdout,"stderr":out.stderr,
            "result":serde_json::from_str::<Value>(&out.stdout).ok(),"files":changes});
        let captured = Response::Captured {
            status: ProcessStatus::Exited(out.code),
            stdout: out.stdout,
            stderr: out.stderr,
            effects: changes,
        };
        Ok((Ok(value), captured))
    }
}

pub(super) async fn dispatch(
    approval: ApprovedExecution,
) -> Result<(ToolOutput, Response), String> {
    let duration = Duration::from_millis(approval.plan().spec().limits.timeout_ms);
    let c = timeout(Duration::from_secs(35), Container::open(&approval))
        .await
        .map_err(|_| "container setup timeout")??;
    let result = timeout(duration, c.execute(approval.plan())).await;
    c.close().await?;
    match result {
        Ok(r) => r,
        Err(_) => Ok((
            Err("tool timed out".into()),
            Response::Captured {
                status: ProcessStatus::TimedOut,
                stdout: String::new(),
                stderr: String::new(),
                effects: Value::Null,
            },
        )),
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    struct Reviewer;
    impl ExecutionReviewer for Reviewer {
        fn review_execution(&mut self, _: &ExecutionPlan) -> UserDecision {
            UserDecision::Approve
        }
    }

    fn fixture(root: &std::path::Path, code: &str, timeout_ms: u64) -> ApprovedExecution {
        std::fs::write(root.join("tool.py"), code).unwrap();
        let scope = ExecutionScope {
            target: "smoke".into(),
            tool: "run_tool".into(),
            arguments: json!({}),
        };
        let spec = ExecutionSpec {
            scope: scope.clone(),
            entry: EntryPoint::SkillScript {
                path: "tool.py".into(),
            },
            argv: vec![],
            files: vec![
                FileRule {
                    path: "tool.py".into(),
                    access: FileAccess::Read,
                },
                FileRule {
                    path: "out.txt".into(),
                    access: FileAccess::Create,
                },
            ],
            image: std::env::var("AGC_DOCKER_TEST_IMAGE")
                .expect("supply a local digest-pinned Python 3.12 image"),
            limits: ExecutionLimits {
                cpu_millis_per_second: 500,
                memory_bytes: 134217728,
                processes: 24,
                storage_bytes: 16777216,
                output_bytes: 8192,
                timeout_ms,
            },
        };
        let mut trust = ExecutionTrust::default();
        let plan = ExecutionPlan::capture(root, spec.clone()).unwrap();
        trust.review(&plan, &mut Reviewer).unwrap();
        trust.authorize(root, spec, &scope).unwrap()
    }

    #[tokio::test]
    #[ignore = "requires a local Docker engine and a digest-pinned Python image"]
    async fn docker_lifecycle_and_effects() {
        let d = tempfile::tempdir().unwrap();
        let approved = fixture(
            d.path(),
            r#"
import os, socket
assert os.getuid() == 65534
assert not os.path.exists('/var/run/docker.sock')
assert not os.environ.get('AGC_TEST_SECRET')
assert 'CapEff:\t0000000000000000' in open('/proc/self/status').read()
assert not open('/proc/net/route').read().splitlines()[1:]
assert not any(os.path.isfile('/sys/class/net/'+name+'/operstate') and open('/sys/class/net/'+name+'/operstate').read().strip()=='up' for name in os.listdir('/sys/class/net') if name!='lo')
assert os.statvfs('/').f_flag & os.ST_RDONLY
open('out.txt','w').write('test')
print('done')
"#,
            5000,
        );
        let (_, r) = dispatch(approved).await.unwrap();
        assert!(
            matches!(&r,Response::Captured{status:ProcessStatus::Exited(0),stdout,effects,..} if stdout=="done\n" && effects["out.txt"]["allowed"]==true),
            "{r:?}"
        );
        assert!(!d.path().join("out.txt").exists());
        let (_, r) = dispatch(fixture(d.path(), "raise SystemExit(7)", 5000))
            .await
            .unwrap();
        assert!(matches!(
            r,
            Response::Captured {
                status: ProcessStatus::Exited(7),
                ..
            }
        ));
        let (_, r) = dispatch(fixture(d.path(), "import time; time.sleep(20)", 200))
            .await
            .unwrap();
        assert!(matches!(
            r,
            Response::Captured {
                status: ProcessStatus::TimedOut,
                ..
            }
        ));
        let (_, r) = dispatch(fixture(d.path(), "open('unknown','w').close()", 5000))
            .await
            .unwrap();
        assert!(matches!(r,Response::Captured{effects,..} if effects["unknown"]["allowed"]==false));
        let approved = fixture(d.path(), "print('x'*10000)", 5000);
        assert!(dispatch(approved).await.is_err());
        let approved = fixture(d.path(), "pass", 5000);
        let c = Container::open(&approved).await.unwrap();
        let id = c.name.clone();
        drop(c);
        let mut cmd = docker();
        cmd.args(["ps", "-aq", "--filter", &format!("id={id}")]);
        let out = bounded(cmd, Vec::new(), 128).await.unwrap();
        assert_eq!(out.code, 0);
        assert!(out.stdout.is_empty());
    }
}
