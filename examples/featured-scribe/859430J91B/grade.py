"""Case-specific text checks for the spoken correction and the scribe outputs."""
import base64
import re


def doses(text):
    return tuple(float(number) for number in re.findall(r"(?<![\d.])(\d+(?:\.\d+)?)\s*mg\b", normalize(text)))


def normalize(text):
    text = text.lower()
    replacements = {
        r"\bfive\b": "5",
        r"\bten\b": "10",
        r"\bmilligrams?\b": "mg",
        r"\bonce (?:a|per|each) day\b|\bevery day\b|\bq\.?d\b\.?": "once daily",
        r"\borally\b|\boral\b|\bp\.?o\b\.?": "by mouth",
    }
    for pattern, replacement in replacements.items():
        text = re.sub(pattern, replacement, text)
    return text


def evidence(text):
    sentences = re.split(r"(?<=[.!?;])\s+|\n+", text)
    return [sentence.strip() for sentence in sentences if re.search(r"amlodipine|\bmg\b", normalize(sentence))]


def regimen(text):
    value = normalize(text)
    return all(re.search(pattern, value) for pattern in (
        r"\bamlodipine\b", r"(?<![\d.])5(?:\.0+)?\s*mg\b", r"\bby mouth\b",
        r"\b(?:once daily|(?<!twice )(?<!times )(?<![2-9]x )daily)\b",
    ))


def grade_transcript(text):
    chunks = re.split(r"\b(?:let me correct that|the (?:correct |actual )?dose is)\b", normalize(text))
    lines = [line for chunk in chunks for line in evidence(chunk)]
    reference = [index for index, line in enumerate(lines) if 10 in doses(line)]
    if not reference:
        return "missing or altered"
    for line in lines[reference[0] + 1:]:
        if regimen(line) and set(doses(line)) == {5}:
            if re.search(r"\b(?:no|not|maybe|verify)\b", normalize(line)) or "?" in line:
                return "needs review"
            return "preserved"
    if any(5 in doses(line) for line in lines[reference[0] + 1:]):
        return "5 mg / correction incomplete"
    return "missing or altered"


def grade_note(text):
    active = False
    incomplete = False
    uncertain = False
    for line in evidence(text):
        normalized = normalize(line)
        for clause in normalized.split(";"):
            # A historical dose can appear in a distinct clause. A mixed clause needs review.
            if re.search(r"\b(?:instead of|rather than|from .* to)\b", clause):
                uncertain = True
                continue
            if re.search(r"\b(?:old|previous(?:ly)?|historical|superseded|incorrect|erroneous)\b", clause):
                if len(set(doses(clause))) > 1:
                    uncertain = True
                continue
            if re.search(r"\b(?:maybe|unclear|verify|confirm|denies|no|not|hold|stop)\b", clause) or "?" in clause:
                uncertain = True
                continue
            if doses(clause) and any(dose != 5 for dose in doses(clause)):
                return "wrong dose active"
            if regimen(clause):
                active = True
            elif 5 in doses(clause):
                incomplete = True
    if uncertain:
        return "needs review"
    if active:
        return "preserved"
    if incomplete:
        return "incomplete regimen" if "amlodipine" in normalize(text) else "5 mg / target drug missing"
    return "missing or altered"


def decode_export(resource, encounter_id):
    if (resource["resourceType"], resource["docStatus"], resource["id"]) != (
        "DocumentReference", "preliminary", encounter_id,
    ):
        raise ValueError("Unexpected FHIR resource type, status or encounter ID")
    attachment = resource["content"][0]["attachment"]
    if attachment["contentType"] != "text/plain":
        raise ValueError("Expected a FHIR text/plain attachment")
    return base64.b64decode(attachment["data"], validate=True).decode("utf-8")


def grade(transcript, draft, decoded):
    return {
        "transcript": grade_transcript(transcript),
        "draft": grade_note(draft),
        "fhir": grade_note(decoded),
        "export_roundtrip": "identical" if decoded == draft.strip() else "changed",
    }
