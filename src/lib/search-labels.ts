// Words for the one-entry search, shared by the entry, the condition line and the sheet.
import type { Messages } from "./locales/en";
import { active, conditions, TEXT, UNSET, type Condition, type ConditionKey, type SearchQuery } from "./search-query";

export function conditionLabel(t: Messages, c: Pick<Condition, "kind" | "value">): string {
  return c.kind === "year" ? t.searchYearValue(c.value) : c.kind === "text" ? t.conditionText(c.value) : c.kind === "unset" ? t.conditionUnset : c.value;
}

export function labelOf(t: Messages, q: SearchQuery, key: ConditionKey): string {
  if (key === TEXT) return t.conditionText(q.text);
  if (key === UNSET) return t.conditionUnset;
  const tag = q.tags.find((x) => x.key === key);
  return tag ? conditionLabel(t, tag) : key;
}

export function kindWord(t: Messages, kind: Condition["kind"]): string {
  return kind === "year" || kind === "unset" ? t.searchKindYear : kind === "tag" ? t.searchKindTag : t.searchKindText;
}

/** The sentence for the conditions that take part in the result. */
export function sentence(t: Messages, q: SearchQuery): string {
  const a = active(q);
  const on = conditions(q).filter((c) => !c.paused);
  return t.searchSentence(
    on.filter((c) => c.kind === "year").map((c) => t.searchYearValue(c.value)),
    on.filter((c) => c.kind === "tag").map((c) => c.value),
    a.mode, a.text, a.yearUnset,
  );
}

/** The word between two neighbouring conditions on the line. */
export function joinWord(t: Messages, q: SearchQuery, a: Condition, b: Condition): string {
  if (a.kind === "text" || a.kind === "unset" || b.kind === "text" || b.kind === "unset") return t.joinAnd;
  if (a.kind === "year" && b.kind === "year") return t.joinOr;
  return q.mode === "all" ? t.joinAnd : t.joinOr;
}
