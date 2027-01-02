//! Pluggable **evaluators** that score a finished [`crate::CaseResult`] against fixture rubrics
//! or external references: [`RulesEvaluator`], [`GoldenEvaluator`], [`ProcessEvaluator`],
//! [`JudgeEvaluator`], and the [`Evaluator`] trait.

mod assertions;
pub mod diagnostics;
mod golden;
mod judge;
pub mod outcome;
mod process;
pub(crate) mod rules;
mod trait_def;

pub use golden::{
    evaluate_for_promotion, GoldenEvaluator, PromotionMeta, PromotionResult,
    PROMOTE_CRITICAL_THRESHOLD, PROMOTE_EFFECTIVENESS_THRESHOLD,
};
pub use judge::{JudgeEvaluator, JUDGE_TEMPERATURE};
pub use process::ProcessEvaluator;
pub use rules::{
    evaluate_case, failed_rules, forbidden_tools_score, gate_on_rules, RuleEvaluation,
    RulesEvaluator, FORBIDDEN_TOOLS_RUBRIC_ID, RULES_RUBRIC_ID,
};
pub use trait_def::{Evaluator, EvaluatorError, EvaluatorKind};
