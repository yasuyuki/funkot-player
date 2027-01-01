import ael
import regex

type RequirementStatus = "normative" | "deprecated" | "superseded"

schema PermanentRequirement[req_id: str](ael.Requirement):
    """A requirement that every implementation of the player meets. The ID is never changed or reused."""
    id = req_id
    subtype = "permanent_requirement"
    status: RequirementStatus = "normative"
    superseded_by?: ael.RequirementRef # The requirement that replaces this one.
    migration_window?: str # How long an implementation may still follow a retired requirement.

    check:
        regex.match(id, "^FP-(ORCH|DATA|AUD|PLAT|UI)-[0-9]{3}$"), "a permanent requirement ID has the form FP-ORCH-001, with area ORCH, DATA, AUD, PLAT or UI"
        superseded_by if status == "superseded", "a superseded requirement must name superseded_by"
        status == "superseded" if superseded_by, "only a superseded requirement has superseded_by"
        (migration_window and len(migration_window.strip()) > 0) if status != "normative", "a retired requirement must state its migration_window"
