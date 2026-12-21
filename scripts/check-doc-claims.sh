#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
ROOT=$(pwd)

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

status=0

DOC_CLAIM_DIRS="docs .claude/plan-phases"

collect_md_files() {
    : > "$TMP/md_files"
    for _dir in $DOC_CLAIM_DIRS; do
        [ -d "$_dir" ] || continue
        find "$_dir" -name '*.md' -type f >> "$TMP/md_files"
    done
    sort -o "$TMP/md_files" "$TMP/md_files"
}

LINE_CITE_RE='[[:alnum:]_./-]*(\.gitignore|\.(rs|ts|svelte|toml|sh|py|json|md)):[0-9]+'
FILE_PATH_RE='(\.gitignore|\.(rs|ts|svelte|toml|sh|py|json|md))(:[0-9].*)?$'
SYMBOL_IDENT_RE='^[A-Za-z_][A-Za-z0-9_]*((::|\.)[A-Za-z_][A-Za-z0-9_]*)*[!]?$'
SYMBOL_FILE_RE='^[A-Za-z0-9_.-]+\.(rs|ts|svelte|toml|sh|py|json|md)$'

check_no_line_citations() {
    failed=0
    collect_md_files
    while IFS= read -r f; do
        grep -nEo "$LINE_CITE_RE" "$f" > "$TMP/hits" 2>/dev/null || true
        while IFS= read -r hit; do
            [ -n "$hit" ] || continue
            lineno=${hit%%:*}
            cite=${hit#*:}
            echo "FAIL: line-number citation in $f:$lineno" >&2
            echo "  $cite is a rotting line number; write \`symbol\`（\`path\`） instead" >&2
            failed=1
        done < "$TMP/hits"
    done < "$TMP/md_files"
    [ "$failed" = 0 ]
}

is_file_like_path() {
    printf '%s' "$1" | grep -qE "$FILE_PATH_RE"
}

path_has_line_number() {
    printf '%s' "$1" | grep -q ':[0-9]'
}

is_resolvable_symbol() {
    printf '%s' "$1" | grep -qE "$SYMBOL_IDENT_RE" && return 0
    printf '%s' "$1" | grep -qE "$SYMBOL_FILE_RE" && return 0
    return 1
}

resolve_citation_file() {
    path=$1
    case "$path" in
        funkot-player/*) path=${path#funkot-player/} ;;
    esac

    if [ -f "$ROOT/$path" ]; then
        printf '%s\n' "$ROOT/$path"
        return 0
    fi

    case "$path" in
        funkot-autodj-for-ui/*)
            sibling=$ROOT/../funkot-autodj-for-ui
            rest=${path#funkot-autodj-for-ui/}
            if [ ! -d "$sibling" ]; then
                return 2
            fi
            if [ -f "$sibling/$rest" ]; then
                printf '%s\n' "$sibling/$rest"
                return 0
            fi
            return 1
            ;;
        funkot-core/*)
            sibling=$ROOT/../funkot-autodj-for-ui
            if [ ! -d "$sibling" ]; then
                return 2
            fi
            if [ -f "$sibling/$path" ]; then
                printf '%s\n' "$sibling/$path"
                return 0
            fi
            return 1
            ;;
        funkot-autodj/*)
            sibling=$ROOT/../funkot-autodj
            rest=${path#funkot-autodj/}
            if [ ! -d "$sibling" ]; then
                return 2
            fi
            if [ -f "$sibling/$rest" ]; then
                printf '%s\n' "$sibling/$rest"
                return 0
            fi
            return 1
            ;;
        *)
            return 1
            ;;
    esac
}

collect_chain_symbols() {
    match=$1
    line=$2
    last=$(printf '%s' "$match" | sed 's/^`//; s/`（`.*//')
    before=${line%%"$match"*}

    rm -f "$TMP/pred_syms"
    : > "$TMP/syms"
    work=$before
    while printf '%s' "$work" | grep -qE '`[^`]+` / $'; do
        pred=$(printf '%s' "$work" | sed 's/.*`\([^`]*\)` \/ $/\1/')
        printf '%s\n' "$pred" >> "$TMP/pred_syms"
        work=$(printf '%s' "$work" | sed 's/`[^`]*` \/ $//')
    done
    if [ -f "$TMP/pred_syms" ]; then
        cat "$TMP/pred_syms" >> "$TMP/syms"
        rm -f "$TMP/pred_syms"
    fi
    printf '%s\n' "$last" >> "$TMP/syms"
}

check_symbols_resolve() {
    failed=0
    deferred=0
    collect_md_files
    while IFS= read -r f; do
        # One grep per file selects the lines that cite; a process per line costs minutes on Windows.
        grep -n '`[^`]*`（`[^`]*`）' "$f" > "$TMP/cite_lines" 2>/dev/null || true
        while IFS= read -r numbered; do
            lineno=${numbered%%:*}
            line=${numbered#*:}
            printf '%s\n' "$line" | grep -o '`[^`]*`（`[^`]*`）' > "$TMP/cites" 2>/dev/null || true
            while IFS= read -r cite; do
                [ -n "$cite" ] || continue
                path=$(printf '%s' "$cite" | sed 's/^`[^`]*`（`//; s/`）$//')
                is_file_like_path "$path" || continue
                path_has_line_number "$path" && continue

                collect_chain_symbols "$cite" "$line"
                while IFS= read -r sym; do
                    [ -n "$sym" ] || continue
                    if ! is_resolvable_symbol "$sym"; then
                        echo "FAIL: unchecked citation in $f:$lineno" >&2
                        echo "  \`$sym\`（\`$path\`） is not a resolvable symbol form; rewrite so the checker can extract it" >&2
                        failed=1
                        continue
                    fi

                    rc=0
                    resolved=$(resolve_citation_file "$path") || rc=$?
                    if [ "$rc" -eq 2 ]; then
                        deferred=$((deferred + 1))
                        continue
                    fi
                    if [ "$rc" -ne 0 ]; then
                        echo "FAIL: symbol citation in $f:$lineno" >&2
                        echo "  \`$sym\`（\`$path\`） — file not found (bare names are not searched; use a repo-relative path)" >&2
                        failed=1
                        continue
                    fi
                    if ! grep -Fq -- "$sym" "$resolved"; then
                        echo "FAIL: symbol citation in $f:$lineno" >&2
                        echo "  \`$sym\` not found in $path; the claim no longer points at the code it names" >&2
                        failed=1
                    fi
                done < "$TMP/syms"
            done < "$TMP/cites"
        done < "$TMP/cite_lines"
    done < "$TMP/md_files"

    echo "doc-claim symbols: deferred $deferred sibling-repo citation(s)"
    [ "$failed" = 0 ]
}

check_store_whats_new_is_windows_audience() {
    f=docs/store-submission.md
    if [ ! -f "$f" ]; then
        echo "FAIL: missing $f" >&2
        return 1
    fi
    awk '
        heading == 0 && /(このバージョンの新機能（[0-9]|What.s new in this version \([0-9]|Yang baru di versi ini \([0-9])/ {
            heading = 1
            next
        }
        heading == 1 && /^```/ {
            if (fence == 0) { fence = 1; next }
            n++
            heading = 0
            fence = 0
            next
        }
        fence == 1 { print }
        END { if (n != 3) exit 2 }
    ' "$f" > "$TMP/whats_new" || {
        echo "FAIL: $f — expected 3 versioned Store what's-new paste blocks" >&2
        return 1
    }
    if [ ! -s "$TMP/whats_new" ]; then
        echo "FAIL: $f Store what's-new paste blocks are empty" >&2
        return 1
    fi
    if grep -Ei 'Android|Pixel|\<APK\>|MediaSession' "$TMP/whats_new"; then
        echo "FAIL: Store listing what's-new is a Windows audience." >&2
        echo "  Write only all-OS changes or Windows-only changes." >&2
        echo "  Android-only notes belong in the GitHub Release body." >&2
        return 1
    fi
    return 0
}

check_no_line_citations || status=1
check_symbols_resolve || status=1
check_store_whats_new_is_windows_audience || status=1

if [ "$status" = 0 ]; then
    echo "doc-claim checks: OK"
fi
exit "$status"
