//! Approve only the synthetic fixture commands constructed by this test binary.
use assert_cmd::Command;
pub trait FixtureReview {
    fn reviewed_fixture(&mut self) -> &mut Self;
}
impl FixtureReview for Command {
    fn reviewed_fixture(&mut self) -> &mut Self {
        let mut preview = std::process::Command::new(self.get_program());
        preview.args(self.get_args()).arg("--preview");
        if let Some(dir) = self.get_current_dir() {
            preview.current_dir(dir);
        }
        for (key, value) in self.get_envs() {
            if let Some(value) = value {
                preview.env(key, value);
            } else {
                preview.env_remove(key);
            }
        }
        let output = preview.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let v: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(v["started"], 0);
        assert_eq!(v["status"], "preview");
        self.args(["--approve-plan", v["sha256"].as_str().unwrap()])
    }
}
