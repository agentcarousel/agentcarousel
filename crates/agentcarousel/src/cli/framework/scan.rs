//! Bounded static inspection. Discover agent declarations and standalone skills without executing them.
use super::*;
use console::style;
use regex::Regex;
use std::path::PathBuf;

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Candidate {
    pub framework: String,
    pub name: String,
    pub entry: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<PathBuf>,
    source: PathBuf,
    line: usize,
}
impl From<Candidate> for (String, String, String) {
    fn from(c: Candidate) -> Self {
        (c.framework, c.name, c.entry)
    }
}

#[derive(Default, Serialize)]
pub(super) struct Scan {
    pub candidates: Vec<Candidate>,
    pub skills: Vec<Skill>,
    pub initialized: std::collections::BTreeSet<PathBuf>,
    pub suites: Vec<PathBuf>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    clues: BTreeMap<PathBuf, &'static str>,
    pub incomplete: bool,
    pub has_suite: bool,
}
impl Scan {
    pub fn describe(&self, workspace: Option<&Path>) -> Result<String, String> {
        let mut lines = Vec::new();
        if workspace.is_none() {
            lines.push(init_view::heading("Candidates"));
        }
        if self.incomplete {
            lines.push(
                style("Partial scan. Narrow the directory or specify the entry explicitly.")
                    .yellow()
                    .to_string(),
            );
        }
        let skills = self.skills.len();
        let agents = self.candidates.len();
        if skills + agents == 0 {
            lines.push("No matching agent entry point or SKILL.md found.".into());
        } else {
            lines.push(format!(
                "  Found {skills} skill{} and {agents} agent{}",
                if skills == 1 { "" } else { "s" },
                if agents == 1 { "" } else { "s" }
            ));
        }
        if !self.initialized.is_empty() {
            lines.push(format!("\n{}", style("Initialized projects").bold().cyan()));
            for dir in &self.initialized {
                lines.push(format!("  {}", dir.display()));
            }
        }
        let mut choices = BTreeMap::new();
        for c in &self.candidates {
            *choices
                .entry(c.directory.as_deref().unwrap_or(Path::new(".")))
                .or_insert(0) += 1;
        }
        for skill in &self.skills {
            *choices.entry(skill.project_dir()).or_insert(0) += 1;
        }
        let guidance = |lines: &mut Vec<String>,
                        dir: &Path,
                        selection: &str|
         -> Result<(), String> {
            let Some(root) = workspace else { return Ok(()) };
            if self.initialized.contains(dir) {
                lines.push("       Already initialized".into());
                return Ok(());
            }
            let path = if dir == Path::new(".") {
                root.to_owned()
            } else if root == Path::new(".") {
                dir.to_owned()
            } else {
                root.join(dir)
            };
            let path = if path.to_string_lossy().starts_with('-') {
                Path::new(".").join(path)
            } else {
                path
            };
            let command = format!("agc init {}", init::command_path(&path)?);
            if choices[dir] > 1 || self.incomplete || (dir == Path::new(".") && choices.len() > 1) {
                lines.push(format!("       Choose manually  {command} {selection}"));
            } else {
                lines.push(format!("       {command}"));
            }
            Ok(())
        };
        if agents > 0 {
            lines.push(format!("\n{}", style("Agents").bold().green()));
        }
        for (i, c) in self.candidates.iter().enumerate() {
            let framework = catalog(&c.framework).map_or(c.framework.as_str(), |f| f.display);
            lines.push(format!(
                "{}  {}  ·  {framework}  ·  {}",
                init_view::option(i + 1, &c.name),
                c.source.display(),
                c.entry
            ));
            if workspace.is_none() {
                lines.push(format!("       Source   {}:{}", c.source.display(), c.line));
            }
            let dir = c.directory.as_deref().unwrap_or(Path::new("."));
            if let Some(project) = c
                .source
                .ancestors()
                .skip(1)
                .find(|p| self.initialized.contains(*p))
            {
                lines.push(format!(
                    "       In initialized project {}",
                    project.display()
                ));
            } else {
                guidance(
                    &mut lines,
                    dir,
                    &format!("--framework {} --entry {}", c.framework, c.entry),
                )?;
            }
        }
        if skills > 0 {
            lines.push(format!("\n{}", style("Skills").bold().magenta()));
        }
        for (i, skill) in self.skills.iter().enumerate() {
            lines.push(format!(
                "{}  {}",
                init_view::option(agents + i + 1, &skill.name),
                skill.instructions.display()
            ));
            guidance(&mut lines, skill.project_dir(), "--skill SKILL.md")?;
            if let Some(issue) = &skill.warning {
                lines.push(format!("       {}", style(issue).yellow()));
            }
            if workspace.is_none() {
                for suite in &skill.suites {
                    lines.push(format!("       Suite    {}", suite.display()));
                }
                if skill.suites.is_empty() {
                    lines.push(format!(
                        "       {}",
                        style("No matching test suite found").yellow()
                    ));
                }
            }
        }
        if !self.clues.is_empty() {
            lines.push(format!("\n{}", style("Project clues").bold().cyan()));
        }
        for (path, kind) in self.clues.iter().take(20) {
            lines.push(format!("  {} — {kind}", path.display()));
        }
        if self.clues.len() > 20 {
            lines.push("More files found. Use --list --verbose --json for all paths.".into());
        }
        // Paths with control characters are excluded during inspection.
        Ok(lines.join("\n"))
    }
}

// Keep byte offsets for source locations and the original name argument.
// Quoted examples can themselves contain complete imports and assignments.
fn python_code(source: &str) -> String {
    let mut bytes = source.as_bytes().to_vec();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        match bytes[i] {
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            quote @ (b'"' | b'\'') => {
                let width = if bytes[i..].starts_with(&[quote; 3]) {
                    3
                } else {
                    1
                };
                let delimiter = &[quote; 3][..width];
                i += width;
                while i < bytes.len() {
                    if bytes[i..].starts_with(delimiter) {
                        i += width;
                        break;
                    }
                    if width == 1 && bytes[i] == b'\n' {
                        break;
                    }
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                    }
                    i += 1;
                }
            }
            _ => {
                i += 1;
                continue;
            }
        }
        for byte in &mut bytes[start..i] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }
    String::from_utf8(bytes).expect("masking whole literals preserves UTF-8")
}

fn test_module(path: &Path) -> bool {
    let file = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    file.starts_with("test_")
        || file.ends_with("_test.py")
        || file == "tests.py"
        || path
            .iter()
            .any(|part| matches!(part.to_str(), Some("tests" | "test" | "__tests__")))
}

pub(super) fn inspect(root: &Path, verbose: bool) -> Result<Scan, String> {
    let mut scan = Scan::default();
    let mut assets = std::collections::BTreeSet::new();
    let assignment=Regex::new(r"(?m)^([a-zA-Z_]\w*)[ \t]*(?::[^=\n]+)?=\s*(?:[^\n#]*?\.compile\s*\(|([\w.]+)(?:\[[^\]\n]+\])?\s*\()").unwrap();
    let import=Regex::new(r"(?m)^(?:from[ \t]+(google\.adk(?:\.\w+)*|agents(?:\.\w+)*|langgraph(?:\.\w+)*)[ \t]+import[ \t]+([^\n#]+)|import[ \t]+(agents|google\.adk(?:\.\w+)*|langgraph(?:\.\w+)*)\b(?:[ \t]+as[ \t]+(\w+))?)").unwrap();
    let name = Regex::new(r#"\bname\s*=\s*["']([\w-]+)["']"#).unwrap();
    let service=Regex::new(r"FastAPI\(|Flask\(|@[\w.]+\.post\(|\.listen\(|http\.ListenAndServe|axum::serve\(|HTTPServer\(|createServer\(").unwrap();
    let mut budget = 32 * 1024 * 1024;
    let walk = walkdir::WalkDir::new(root)
        .follow_root_links(false)
        .max_depth(10)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            e.depth() == 0
                || (!n.starts_with('.')
                    && !matches!(
                        &*n,
                        "venv"
                            | "build"
                            | "target"
                            | "node_modules"
                            | "dist"
                            | "__pycache__"
                            | "vendor"
                    ))
        });
    for (i, item) in walk.enumerate() {
        if i >= 5000 {
            scan.incomplete = true;
            break;
        }
        let item = match item {
            Ok(v) => v,
            Err(e) if e.depth() == 0 => return Err(e.to_string()),
            Err(_) => {
                scan.incomplete = true;
                continue;
            }
        };
        if item.file_type().is_dir() && item.depth() == 10 {
            scan.incomplete = true;
        }
        if item.file_type().is_dir() {
            let dir = item.path().strip_prefix(root).unwrap();
            if dir.to_str().is_some_and(|s| !s.contains(char::is_control))
                && item
                    .path()
                    .join(".agc")
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_dir())
                && item
                    .path()
                    .join(".agc/project.toml")
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file())
            {
                scan.initialized.insert(if item.depth() == 0 {
                    ".".into()
                } else {
                    dir.into()
                });
            }
        }
        if !item.file_type().is_file() {
            continue;
        }
        let path = item.path().strip_prefix(root).unwrap();
        if path.to_str().is_none_or(|s| s.contains(char::is_control)) {
            scan.incomplete = true;
            continue;
        }
        if matches!(item.file_name().to_str(), Some("cases.yaml" | "cases.yml")) {
            scan.suites.push(path.to_owned());
            scan.has_suite = true;
        }
        if test_module(path) {
            if verbose && path.extension().is_some_and(|ext| ext == "py") {
                scan.clues.insert(path.into(), "Test module skipped");
            }
            continue;
        }
        let file = item.file_name().to_string_lossy();
        if matches!(&*file, "prompt.md" | "responses.json") {
            assets.insert(path.to_owned());
        }
        let clue = match &*file {
            "cases.yaml" | "cases.yml" => Some(
                "Possible fixture suite. Run agc run --offline with this path from the project directory.",
            ),
            "prompt.md" => Some("Prompt"),
            "scope.yaml" => Some("Scope profile"),
            "bundle.manifest.json" => Some("Bundle manifest"),
            "Dockerfile"
            | "docker-compose.yaml"
            | "docker-compose.yml"
            | "compose.yaml"
            | "compose.yml" => Some("Service configuration"),
            "package.json" | "Cargo.toml" | "pyproject.toml" | "requirements.txt" | "go.mod"
            | "Pipfile" | "langgraph.json" => Some("Project manifest"),
            "main.py" | "app.py" | "agent.py" | "index.ts" | "index.js" | "server.js"
            | "server.ts" | "main.rs" | "main.go" => Some("Possible application entry file"),
            _ => None,
        };
        if let Some(kind) = clue.filter(|_| verbose) {
            scan.clues.insert(path.into(), kind);
        }
        let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("");
        if file != "SKILL.md" && !matches!(ext, "py" | "ts" | "js" | "mjs" | "rs" | "go") {
            continue;
        }
        let Ok(meta) = item.metadata() else {
            scan.incomplete = true;
            continue;
        };
        if meta.len() > 512000 || meta.len() > budget {
            scan.incomplete = true;
            continue;
        }
        budget -= meta.len();
        let Ok(src) = fs::read_to_string(item.path()) else {
            scan.incomplete = true;
            continue;
        };
        if file == "SKILL.md" {
            scan.skills.push(Skill::read(path, &src, root));
            continue;
        }
        if verbose && service.is_match(&src) {
            scan.clues.insert(
                path.into(),
                "Possible HTTP service. Confirm the protocol and local URL.",
            );
        }
        if ext != "py" {
            continue;
        }
        let code = python_code(&src);
        let mut constructors = BTreeMap::new();
        let mut graph = false;
        for cap in import.captures_iter(&code) {
            let package = cap.get(1).or(cap.get(3)).unwrap().as_str();
            let framework = if package.starts_with("google.") {
                "google-adk"
            } else if package.starts_with("langgraph") {
                graph = true;
                "langgraph"
            } else {
                "openai-agents"
            };
            if verbose {
                scan.clues.insert(path.into(), framework);
            }
            if let Some(names) = cap.get(2) {
                for spec in names.as_str().trim_matches(['(', ')']).split(',') {
                    let mut parts = spec.split_whitespace();
                    let Some(symbol) = parts.next() else { continue };
                    let alias = parts.nth(1).unwrap_or(symbol);
                    if matches!(
                        symbol,
                        "Agent" | "LlmAgent" | "create_react_agent" | "create_agent"
                    ) {
                        constructors.insert(alias.to_owned(), framework);
                    }
                }
            } else {
                let prefix = cap.get(4).map_or(package, |m| m.as_str());
                for symbol in ["Agent", "LlmAgent", "create_react_agent"] {
                    constructors.insert(format!("{prefix}.{symbol}"), framework);
                }
            }
        }
        let module = path
            .with_extension("")
            .to_string_lossy()
            .replace(['/', '\\'], ".");
        let module = module.strip_suffix(".__init__").unwrap_or(&module);
        let mut previous = 0;
        let mut line = 1;
        for cap in assignment.captures_iter(&code) {
            let call = cap.get(2).map_or("", |m| m.as_str());
            let framework = if graph && call.is_empty() {
                "langgraph"
            } else if let Some(id) = constructors.get(call) {
                *id
            } else {
                continue;
            };
            let mut entry = format!("{module}:{}", &cap[1]);
            // A workspace directory such as parcel-desk cannot be part of
            // a Python import path. Show the entry relative to its own folder.
            let mut directory = None;
            if validate_entry(framework, &entry).is_err() {
                let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) else {
                    continue;
                };
                let Some(stem) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| *s != "__init__")
                else {
                    continue;
                };
                entry = format!("{stem}:{}", &cap[1]);
                if validate_entry(framework, &entry).is_err() {
                    continue;
                }
                directory = Some(parent.to_path_buf());
            }
            let matched = cap.get(0).unwrap();
            line += src[previous..matched.start()]
                .bytes()
                .filter(|&b| b == b'\n')
                .count();
            previous = matched.start();
            let rest = &src[matched.end()..];
            let body = rest[..rest.floor_char_boundary(rest.len().min(4096))]
                .split(')')
                .next()
                .unwrap_or("");
            let label = name
                .captures(body)
                .filter(|c| valid_id(&c[1]))
                .map_or(&cap[1], |c| c.get(1).unwrap().as_str());
            scan.candidates.push(Candidate {
                framework: framework.into(),
                name: label.into(),
                entry,
                directory,
                source: path.into(),
                line,
            });
        }
    }
    for skill in &mut scan.skills {
        let dir = skill.directory();
        let fixtures = dir.join("fixtures");
        let named = fixtures.join(&skill.name);
        let mocks = dir.join("mocks/responses.json");
        skill.suites = scan
            .suites
            .iter()
            .filter(|p| {
                p.parent()
                    .is_some_and(|parent| parent == dir || parent == fixtures || parent == named)
            })
            .cloned()
            .collect();
        skill.prompt = [named, fixtures, skill.directory().to_owned()]
            .into_iter()
            .map(|d| d.join("prompt.md"))
            .find(|p| assets.contains(p));
        skill.mocks = assets.contains(&mocks).then_some(mocks);
    }
    scan.candidates.sort();
    Ok(scan)
}

#[derive(Default, Serialize)]
pub(super) struct Skill {
    pub name: String,
    pub instructions: PathBuf,
    pub suites: Vec<PathBuf>,
    pub prompt: Option<PathBuf>,
    pub mocks: Option<PathBuf>,
    pub warning: Option<String>,
}

impl Skill {
    pub fn directory(&self) -> &Path {
        self.instructions.parent().unwrap()
    }

    fn project_dir(&self) -> &Path {
        self.instructions
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }

    pub(super) fn read(path: &Path, src: &str, root: &Path) -> Self {
        #[derive(Deserialize)]
        struct Metadata {
            name: String,
        }
        let mut lines = src.lines();
        let mut header = String::new();
        let mut closed = false;
        if lines.next().is_some_and(|s| s.trim() == "---") {
            for line in lines {
                if line.trim_end() == "---" {
                    closed = true;
                    break;
                }
                header.push_str(line);
                header.push('\n');
            }
        }
        let mut skill = Self {
            instructions: path.into(),
            ..Self::default()
        };
        match serde_yaml::from_str::<Metadata>(&header) {
            Ok(meta) if closed && valid_id(&meta.name) => skill.name = meta.name,
            _ => {
                skill.name = root
                    .join(path)
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|s| s.to_str())
                    .filter(|s| valid_id(s))
                    .unwrap_or("skill")
                    .into();
                skill.warning = Some("Check SKILL.md frontmatter. Expected a name between --- lines. Using a fallback name.".into());
            }
        }
        skill
    }
}
