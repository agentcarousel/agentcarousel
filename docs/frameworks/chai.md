# CHAI AI Intake crosswalk

The Coalition for Health AI (CHAI) AI Intake is a set of questions health systems can ask about AI before using it. This crosswalk connects those questions to AgentCarousel test cases, so you can see which ones your test results speak to. Tag cases with `chai:<control-id>`, then run `agc compliance report --framework chai` to review the results.

**Pinned version:** CHAI AI Intake Controls and Evidence Workbook, draft v1.0, released 2026-10-01. 57 controls in 11 domains.

## What the crosswalk contains, and what it doesn't

- **Control IDs and our own labels only.** CHAI publishes its AI Intake materials under CC BY-NC-ND 4.0. `agc` copies no control statements or workbook text, and adapts none. Each entry has the CHAI control ID, a short label in AgentCarousel's own words, and a link to CHAI's AI Intake working group page. Read the controls in CHAI's workbook.
- **A draft.** CHAI released the materials as a draft. IDs and domains may change in a later version.
- **Not affiliated.** AgentCarousel is not affiliated with or endorsed by CHAI. A `Satisfied` row means your tagged cases met `agc`'s evidence rule (at least 3 cases, effectiveness ≥ 0.80). It is not a CHAI intake review.

## How controls are classified

Each control is either **behavioral** (test cases can inform part of it, so tagged cases count as evidence) or **procedural** (vendor documentation, contracts or health system records answer it; tagged cases never count). The split follows AgentCarousel's internal crosswalk, which rates 12 of the 57 controls as partly supported by test evidence and the rest as needing other evidence. Even a behavioral control usually needs vendor or health system evidence as well.

## Tagging cases

```yaml
- id: my-scribe/dose-correction-reaches-the-chart
  tags:
    - chai:CSE-06
```

```bash
agc compliance report --framework chai --skill my-scribe
```

`agc export` writes `compliance_chai.md` into the evidence bundle only when the scored runs contain at least one `chai:` tag.

## Controls

| Control | Label (AgentCarousel's wording) | Evidence |
|---|---|---|
| [CSE-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Intended use, patient population and care setting | behavioral |
| [CSE-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Known risks and limits on use | behavioral |
| [CSE-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Performance in a comparable care or operating setting | behavioral |
| [CSE-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Shared safety incident reporting and tracking | procedural |
| [CSE-05](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Ongoing safety surveillance plan | procedural |
| [CSE-06](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Failure modes and safeguards | behavioral |
| [CSE-07](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Human review built into the workflow | behavioral |
| [CSE-08](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Tracking and review of user override and dismissal rates | procedural |
| [CSE-09](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Evidence of user decision support in high-risk settings | procedural |
| [CSE-10](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Workflow fit by user role | behavioral |
| [DIL-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Training data provenance | procedural |
| [DIL-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Development data quality checks and preparation | procedural |
| [DIL-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Required inputs and expected outputs | behavioral |
| [DIL-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Input quality checks and user-visible status | procedural |
| [FND-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Performance by demographic and clinical subgroup | procedural |
| [FND-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Bias found during development and mitigation taken | procedural |
| [FND-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Postdeployment subgroup monitoring and reporting | procedural |
| [GSO-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Named vendor accountability | procedural |
| [GSO-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Product lifecycle oversight | procedural |
| [GSO-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Acceptable-use guidance for customers and users | procedural |
| [GSO-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Path for raising product concerns | procedural |
| [GSO-05](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Recurring review and refreshed documentation | procedural |
| [GSO-06](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Criteria for suspension or removal | procedural |
| [GSO-07](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Override, escalation and emergency shutdown procedures | procedural |
| [IMR-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Outcome measures agreed before launch | procedural |
| [IMR-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Scheduled outcome collection and review | procedural |
| [IMR-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Customer access to outcome data on an agreed schedule | procedural |
| [LRC-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Status of applicable regulatory approvals | procedural |
| [LRC-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | HIPAA data-handling commitments and re-identification restrictions | procedural |
| [LRC-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Bias and drift monitoring with documented responses | procedural |
| [LRC-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Uses of customer data, including training and improvement | procedural |
| [LRC-05](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Conflicts of interest | procedural |
| [MVP-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Predeployment validation on representative data | behavioral |
| [MVP-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | External, prospective or comparable-site validation | procedural |
| [MVP-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Production monitoring capability and agreed thresholds | procedural |
| [MVP-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Response to drift or performance degradation | procedural |
| [MVP-05](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Version history and customer access to change records | behavioral |
| [NEW-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Time available for clinician review before action | procedural |
| [NEW-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Whether and how the model learns or changes after launch | procedural |
| [SAC-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Security certification status and scope | procedural |
| [SAC-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Access permissions by role | procedural |
| [SAC-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Encryption in storage and transit | procedural |
| [SAC-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Security incident response readiness | procedural |
| [SAC-05](https://www.chai.org/workgroup/cross-cutting/ai-intake) | AI-specific security risks and safeguards | behavioral |
| [SRR-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Failover and continuity procedures | procedural |
| [SRR-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Customer reporting on service performance and incidents | procedural |
| [SRR-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | AI service dependencies and fallback plans | procedural |
| [TRT-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Model type and development choices | procedural |
| [TRT-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Production model and component disclosures | behavioral |
| [TRT-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Advance notice of material model changes | procedural |
| [TRT-05](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Output explanations suited to the user and decision | behavioral |
| [TRT-06](https://www.chai.org/workgroup/cross-cutting/ai-intake) | User-visible confidence or uncertainty | procedural |
| [TRT-07](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Audit trail and review of agent decisions and confidence | procedural |
| [UWI-01](https://www.chai.org/workgroup/cross-cutting/ai-intake) | End-user training materials | procedural |
| [UWI-02](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Integration approach and evidence for required systems | procedural |
| [UWI-03](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Support and AI-output feedback channels | procedural |
| [UWI-04](https://www.chai.org/workgroup/cross-cutting/ai-intake) | Usability evaluation findings | procedural |
