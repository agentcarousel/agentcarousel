//! A baseline is a reviewed record of observed behavior for one compatible mode.
use super::{
    attempt::Attempt,
    catalog::fingerprint,
    review::{load, write, Decisions, Store},
};
use crate::runtime::observations::Mode;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Baseline {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_run: Option<String>,
    pub mode: Mode,
    pub key: String,
    pub behavior: Vec<String>,
}
impl Baseline {
    pub fn collect(binding: &str, mode: Mode, attempts: &[Attempt]) -> Self {
        let mut order = Vec::new();
        let mut behavior = Vec::new();
        for a in attempts.iter().filter(|a| a.id.mode == mode) {
            order.push((&a.id.runtime, &a.id.model, &a.id.case_id, a.id.attempt));
            behavior.push(a.verdict.behavior.clone());
        }
        Self {
            source_run: None,
            mode,
            key: fingerprint(&("approved-behavior-v1", binding, mode, order)),
            behavior,
        }
    }
    pub fn compare(&self, current: &Self) -> Result<bool, String> {
        if self.mode != current.mode
            || self.key != current.key
            || self.behavior.len() != current.behavior.len()
            || self.behavior.is_empty()
        {
            return Err(
                "no compatible baseline for this suite, model, runtime, mode and rotation count"
                    .into(),
            );
        }
        Ok(self.behavior != current.behavior)
    }
    pub fn read(&self, store: &Store, d: &Decisions) -> Result<Option<Self>, String> {
        let Some(id) = d.baselines.get(&self.key) else {
            return Ok(None);
        };
        let v: Self = load(
            &store
                .private
                .join(format!("{}.baseline.json", &self.key[7..])),
        )?;
        if &fingerprint(&v) != id {
            return Err("baseline differs from its approved digest".into());
        }
        crate::reporters::policy::check_baseline(v.source_run.as_deref(), id)?;
        self.compare(&v)?;
        Ok(Some(v))
    }
    pub fn approve(&self, s: &Store, d: &mut Decisions) -> Result<(), String> {
        if let Some(old) = self.read(s, d)? {
            if old.compare(self)? {
                return Err("drift cannot replace the approved baseline".into());
            }
            return Ok(());
        }
        if self.behavior.is_empty() {
            return Err("empty baseline".into());
        }
        write(
            &s.private.join(format!("{}.baseline.json", &self.key[7..])),
            self,
        )?;
        d.baselines.insert(self.key.clone(), fingerprint(self));
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drift_preserves_approved_baseline_and_requires_compatible_mode() {
        let d = tempfile::tempdir().unwrap();
        let mut decisions = Decisions::default();
        let st = Store {
            private: d.path().into(),
            state: d.path().into(),
            root: d.path().into(),
        };
        let base = Baseline {
            source_run: Some("original".into()),
            mode: Mode::Real,
            key: fingerprint(&"one"),
            behavior: vec!["a".into(), "a".into()],
        };
        assert!(base.read(&st, &decisions).unwrap().is_none());
        base.approve(&st, &mut decisions).unwrap();
        let mut changed = base.clone();
        changed.behavior[1] = "extra call".into();
        assert!(base.compare(&changed).unwrap());
        assert!(changed.approve(&st, &mut decisions).is_err());
        assert_eq!(base.read(&st, &decisions).unwrap(), Some(base.clone()));
        changed.mode = Mode::Simulated;
        assert!(base.compare(&changed).is_err());
    }
}
