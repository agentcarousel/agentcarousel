//! Read only regular, bounded instruction and entry files. Never import a target.
use super::super::observations::InstructionSource;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

pub(super) fn hash(data: impl AsRef<[u8]>) -> String {
    format!(
        "sha256:{}",
        crate::core::hex_util::hex_lower(&Sha256::digest(data))
    )
}

pub(super) fn fingerprint(value: &impl Serialize) -> String {
    hash(serde_json::to_vec(value).expect("serializable runtime record"))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Skill {
    pub source: InstructionSource,
    pub description: String,
    pub text: String,
    pub scripts: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Catalog {
    pub skills: BTreeMap<String, Skill>,
    pub files: BTreeMap<String, String>,
    pub entries: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Header {
    name: String,
    description: String,
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn read(root: &Path, name: &str, remaining: &mut usize) -> Result<String, String> {
    if !name.split('/').all(valid_name) {
        return Err("unsafe project path".into());
    }
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::MetadataExt;
        let dir = File::open(root).map_err(|_| "cannot open project")?;
        let f = super::super::permissions::open_input(&dir, name)
            .map_err(|_| "cannot safely open input")?;
        let meta = f.metadata().map_err(|_| "missing project metadata")?;
        if meta.nlink() != 1
            || meta.dev()
                != dir
                    .metadata()
                    .map_err(|_| "missing project directory")?
                    .dev()
        {
            return Err("aliased project input".into());
        }
        f
    };
    #[cfg(not(unix))]
    let file = File::open(root.join(name)).map_err(|_| "cannot read input")?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err("expected regular project file".into());
    }
    let mut out = String::new();
    file.take(262145)
        .read_to_string(&mut out)
        .map_err(|_| "invalid UTF-8 input")?;
    if out.len() > 262144 || out.len() > *remaining || out.contains('\0') {
        return Err("invalid or oversized project input".into());
    }
    *remaining -= out.len();
    Ok(out)
}

pub(super) fn inventory(root: &Path) -> Result<Catalog, String> {
    let mut files = BTreeMap::new();
    let mut skills = BTreeMap::new();
    let mut entries = BTreeMap::new();
    let mut remaining = 2 * 1024 * 1024;
    let mut names = Vec::new();
    for (idx, entry) in walkdir::WalkDir::new(root)
        .follow_links(false)
        .max_depth(8)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || e.file_name().to_str().is_some_and(|s| {
                    !s.starts_with('.')
                        && !matches!(s, "target" | "node_modules" | "__pycache__" | "venv")
                })
        })
        .enumerate()
    {
        if idx >= 10000 {
            return Err("project inspection limit exceeded".into());
        }
        let entry = entry.map_err(|_| "inaccessible project path")?;
        let name = entry
            .file_name()
            .to_str()
            .ok_or("invalid project filename")?;
        if entry.file_type().is_dir() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .map_err(|_| "outside project")?
            .to_str()
            .ok_or("invalid path")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if !matches!(
            name,
            "SKILL.md" | "agent.py" | "server.py" | "agc-agent.json"
        ) && !(name.ends_with(".py") && rel.split('/').any(|s| s == "scripts"))
        {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err("linked project input".into());
        }
        names.push(rel);
    }
    names.sort();
    for path in &names {
        let text = read(root, path, &mut remaining)?;
        files.insert(path.clone(), hash(&text));
        if path.ends_with("SKILL.md") {
            let normalized = text.replace("\r\n", "\n");
            let (header, body) = normalized
                .strip_prefix("---\n")
                .and_then(|s| s.split_once("\n---\n"))
                .ok_or("SKILL.md needs front matter")?;
            let Header { name, description } =
                serde_yaml::from_str(header).map_err(|_| "invalid skill header")?;
            if !valid_name(&name)
                || description.trim().is_empty()
                || description.len() > 2048
                || body.trim().is_empty()
            {
                return Err("invalid skill metadata or empty instructions".into());
            }
            let prefix = format!("{}scripts/", path.trim_end_matches("SKILL.md"));
            let mut scripts = BTreeMap::new();
            for script in names
                .iter()
                .filter(|s| s.starts_with(&prefix) && s.ends_with(".py"))
            {
                let base = Path::new(script)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid script filename")?;
                let tool = format!("run_{}", base.replace(['-', '.'], "_"));
                if scripts.insert(tool, script.clone()).is_some() {
                    return Err("ambiguous script tool name".into());
                }
            }
            let source = InstructionSource {
                skill: name.clone(),
                path: path.clone(),
                sha256: hash(&text),
            };
            if skills
                .insert(
                    name,
                    Skill {
                        source,
                        description,
                        text,
                        scripts,
                    },
                )
                .is_some()
            {
                return Err("duplicate skill name".into());
            }
        } else if path.ends_with("agent.py")
            && text.contains("google.adk")
            && text.contains("root_agent")
        {
            entries.insert(path.clone(), "google-adk".to_string());
        } else if path.ends_with("server.py") || path.ends_with("agc-agent.json") {
            entries.insert(path.clone(), "http".to_string());
        }
    }
    if skills.is_empty() && entries.is_empty() {
        return Err("no supported skill or agent found".into());
    }
    Ok(Catalog {
        skills,
        files,
        entries,
    })
}

impl Catalog {
    pub fn choices(&self) -> Vec<(&str, &str)> {
        self.skills
            .iter()
            .map(|(name, s)| (name.as_str(), s.description.as_str()))
            .collect()
    }
    pub fn selected(&self, name: &str, expected: &str) -> Result<&Skill, String> {
        let skill = self.skills.get(name).ok_or("unknown skill")?;
        if skill.source.sha256 != expected || hash(&skill.text) != expected {
            return Err("skill source changed".into());
        }
        Ok(skill)
    }
    pub fn sources(&self, root: &Path) -> Result<BTreeMap<String, String>, String> {
        let mut remaining = 2 * 1024 * 1024;
        self.files
            .iter()
            .map(|(path, digest)| {
                let text = read(root, path, &mut remaining)?;
                if &hash(&text) != digest {
                    return Err("source changed during inspection".into());
                }
                Ok((path.clone(), text))
            })
            .collect()
    }
}

/// Candidate source links. The user reviews any inferred requirement separately.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct SourceLine {
    pub path: String,
    pub digest: String,
    pub line: usize,
    pub quote: String,
}

pub(super) fn source_lines(sources: &BTreeMap<String, String>) -> Vec<SourceLine> {
    let mut links = Vec::new();
    for (path, text) in sources {
        let digest = hash(text);
        for (i, s) in text.lines().enumerate() {
            if !s.trim().is_empty() && s.trim() != "---" {
                links.push(SourceLine {
                    path: path.clone(),
                    digest: digest.clone(),
                    line: i + 1,
                    quote: s.to_string(),
                });
            }
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn skill(root: &Path, folder: &str, name: &str) {
        let path = root.join(folder);
        fs::create_dir_all(path.join("scripts")).unwrap();
        fs::write(
            path.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: greet a person\n---\nPRIVATE instructions"),
        )
        .unwrap();
        fs::write(
            path.join("scripts/check.py"),
            "raise RuntimeError('never execute')",
        )
        .unwrap();
    }
    #[test]
    fn catalog_hides_bodies_and_binds_selection() {
        let tmp = tempfile::tempdir().unwrap();
        skill(tmp.path(), "a", "first");
        skill(tmp.path(), "b", "second");
        let mut c = inventory(tmp.path()).unwrap();
        assert_eq!(c.choices().len(), 2);
        let lines = source_lines(&c.sources(tmp.path()).unwrap());
        assert!(lines.iter().any(|l| l.path == "a/scripts/check.py"
            && l.line == 1
            && l.quote.contains("never execute")));
        assert!(lines
            .iter()
            .any(|l| l.path == "a/SKILL.md" && l.digest == c.skills["first"].source.sha256));
        assert!(!serde_json::to_string(&c.choices())
            .unwrap()
            .contains("PRIVATE"));
        let digest = c.skills["first"].source.sha256.clone();
        assert_eq!(
            c.selected("first", &digest).unwrap().scripts["run_check"],
            "a/scripts/check.py"
        );
        assert!(c.selected("unknown", &digest).is_err());
        c.skills.get_mut("first").unwrap().text.push('x');
        assert!(c.selected("first", &digest).is_err());
        skill(tmp.path(), "c", "second");
        assert!(inventory(tmp.path()).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn inventory_rejects_linked_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("elsewhere", tmp.path().join("SKILL.md")).unwrap();
        assert!(inventory(tmp.path()).is_err())
    }
}
