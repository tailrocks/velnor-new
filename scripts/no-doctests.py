#!/usr/bin/env python3
import itertools
import re
import sys
from collections import defaultdict
from pathlib import Path

IDENT = re.compile(r"[^\W\d]\w*")
NUMBER = re.compile(r"\d[\w.]*")
LINE_DOC = re.compile(r"//(?:!|/(?!/))")
CONTAINER = r"(?:>[ \t]*|(?:[-*+]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\][ \t]+)?|\[\^[^\]\s]+\]:[ \t]*)*"
MARKER = r"[ \t]*(?:>|(?:[-*+]|\d{1,9}[.)])(?=[ \t])|\[\^[^\]\s]+\]:)"
FENCE_OPEN = r"(?:`{3,}(?=[^`\n]*$)|~{3,})"
FENCE_START = re.compile(r"[ \t]*(?:`{3,}|~{3,})")
LINE_FENCE = re.compile(r"[ \t]*" + CONTAINER + FENCE_OPEN)
LINE_INDENT = re.compile(r"(?:" + MARKER + r")* {5,}\S")
ATTR_INDENT = re.compile(r" {4,}\S|(?:" + MARKER + r")+ {5,}\S")
HTML6_TAGS = (
    "address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt"
    "|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu"
    "|menuitem|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr"
    "|track|ul"
)
RAW_TAGS = "script|pre|style|textarea"


def ascii_ci(text):
    return "".join(f"[{char}{char.upper()}]" if "a" <= char <= "z" else char for char in text)


HTML_BLOCK6 = re.compile(r"[ ]{0,3}</?(?:" + ascii_ci(HTML6_TAGS) + r")(?=[ \t>]|/>|$)")
TAG_OPEN = r"<[A-Za-z][A-Za-z0-9-]*(?:[ \t]+[A-Za-z_:][A-Za-z0-9_.:-]*(?:[ \t]*=[ \t]*(?:[^ \t\"'=<>`]+|'[^']*'|\"[^\"]*\"))?)*[ \t]*/?>"
TAG_CLOSE = r"</[A-Za-z][A-Za-z0-9-]*[ \t]*>"
HTML_BLOCK7 = re.compile(r"[ ]{0,3}(?:" + TAG_OPEN + "|" + TAG_CLOSE + r")[ \t]*$")
RAW_OPEN = re.compile(r"[ ]{0,3}(?:<(" + ascii_ci(RAW_TAGS) + r")(?=[ \t\n\v\f\r>]|$)|<!--|<\?|<!\[CDATA\[|<![A-Za-z])")
RAW_END = {"<!--": "-->", "<?": "?>", "<![cdata[": "]]>"}
SINGLE_QUOTE = re.compile(r" {0,3}>[ \t]?")
NON_PROSE = re.compile(r"[ \t]*(?:#{1,6}(?:[ \t]|$)|(?:[-*+]|\d{1,9}[.)])(?:[ \t]|$)|\[\^[^\]\s]+\]:[ \t]*$)")
TABLE_DELIM = re.compile(r"[ \t]*\|?[ \t]*:?-{1,}:?[ \t]*(?:\|[ \t]*:?-{1,}:?[ \t]*)*\|?[ \t]*$")
TABLE_PIPE = re.compile(r"(?<!\\)\|")
TABLE_BREAK = re.compile(r"[ \t]*(?:>|#{1,6}(?:[ \t]|$)|`{3,}|~{3,}|(?:[-*+]|\d{1,9}[.)])(?:[ \t]|$)|\[\^[^\]\s]+\]:)")
SETEXT_DASH = re.compile(r" {0,3}-+[ \t]*$")
THEMATIC_BREAK = re.compile(r"[ ]{0,3}(?:(?:\*[ \t]*){3,}|(?:-[ \t]*){3,}|(?:_[ \t]*){3,})$")
EQ_UNDERLINE = re.compile(r" {0,3}=+[ \t]*$")
FOOTNOTE_DEF = re.compile(r"[ \t]*\[\^[^\]\s]+\]:")
LIST_MARK = re.compile(r"[ \t]*(?:[-*+]|\d{1,9}[.)])(?=[ \t]|$)[ \t]*(?:\[[ xX]\][ \t]+)?")
LIST_ITEM = re.compile(r"([ \t]*(?:[-*+]|\d{1,9}[.)]))(?:[ \t]+|$)")
LIST_CODE = re.compile(r"[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]{5,}\S")
NESTED_LIST_CODE = re.compile(r"[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+(?:[-*+]|\d{1,9}[.)])[ \t]{5,}\S")
TASK_CODE = re.compile(r"[ \t]*(?:(?:[-*+]|\d{1,9}[.)])[ \t]+)+\[[ xX]\] {4,}\S")
ORDERED_LEAD = re.compile(r"[ \t]*(?:>[ \t]*)*(\d{1,9})[.)](?=[ \t])")
NEWLINE = re.compile(r"\r\n|\r|\n")
DOC_OPEN = re.compile(r"/\*(?:!|\*(?![*/]))")
DOC_EQ = re.compile(r"\s*=(?!=)")
DOC_INCLUDE = re.compile(r"\s*=\s*include_str!")
STRING_ESCAPE = re.compile(r"\\(?:x([0-9a-fA-F]{2})|u\{([0-9a-fA-F_]{1,8})\}|(\r?\n[ \t\r\n]*)|(.))", re.S)
SIMPLE_ESCAPE = {"n": "\n", "r": "\r", "t": "\t", "0": "\0", "\\": "\\", "'": "'", '"': '"'}
RAW_PREFIX = {"r", "br", "cr"}
BYTE_PREFIX = {"b", "c"}
DOC_HINT = ("///", "//!", "/**", "/*!", "doc")
MAX_DOC_STATES = 64


class TooManyDocStates(Exception):
    pass


def block_end(src, i):
    depth = 0
    while i < len(src):
        if src.startswith("/*", i):
            depth += 1
            i += 2
        elif src.startswith("*/", i):
            depth -= 1
            i += 2
            if depth == 0:
                return i
        else:
            i += 1
    return len(src)


def skip_trivia(src, i):
    while i < len(src):
        if src[i].isspace():
            i += 1
        elif src.startswith("/*", i):
            i = block_end(src, i)
        elif src.startswith("//", i):
            k = src.find("\n", i)
            i = len(src) if k < 0 else k
        else:
            break
    return i


def skip_string(src, i):
    i += 1
    while i < len(src):
        if src[i] == "\\":
            i += 2
        elif src[i] == '"':
            return i + 1
        else:
            i += 1
    return len(src)


def skip_raw(src, i):
    j = i + 1
    while j < len(src) and src[j] == "#":
        j += 1
    if j >= len(src) or src[j] != '"':
        return None
    close = '"' + "#" * (j - i - 1)
    k = src.find(close, j + 1)
    return len(src) if k < 0 else k + len(close)


def skip_char(src, i):
    if i + 1 < len(src) and src[i + 1] == "\\":
        k = src.find("'", i + 3)
        return k + 1 if k >= 0 else None
    if i + 2 < len(src) and src[i + 2] == "'":
        return i + 3
    return None


def attr_open(src, i):
    k = skip_trivia(src, i + 1)
    if src.startswith("!", k):
        k = skip_trivia(src, k + 1)
    return k + 1 if src.startswith("[", k) else None


def expand_tabs(text):
    return text.expandtabs(4)


def doc_text_tabs(text):
    if text[:1] in (" ", "\t"):
        return " " + text[1:].expandtabs(4)
    return text.expandtabs(4)


def line_indent_text(body):
    if body[:1] in (" ", "\t"):
        return " " + expand_tabs(body[1:])
    return expand_tabs(body)


def new_doc_state(ident):
    return {"html": False, "prose": None, "raw": None, "depth": 0, "item": None, "lists": (), "footnote": None, "table_head": None, "table": None, "empty": None, "kind": None, "id": ident}


def doc_state_for(state, kind, ids):
    if state["kind"] not in (None, kind):
        state = new_doc_state(next(ids))
    state["kind"] = kind
    return state


def lead_ws(line):
    return len(line) - len(line.lstrip(" \t"))


def fragment_indent(lines):
    return min((lead_ws(line) for line in lines if line.strip()), default=None)


def world_indents(frags):
    add = 1 if len({sugared for sugared, _ in frags}) == 2 else 0
    widths = [indent + (0 if sugared else add) for sugared, indent in frags if indent is not None]
    if not widths:
        return 0, 0
    least = min(widths)
    return least, least - add if least > 0 else least


def item_indents(frags):
    guards = sorted({guard for _, _, scopes in frags for guard in scopes})
    if len(guards) > 8:
        return 0, 0
    worlds = []
    for mask in itertools.product((False, True), repeat=len(guards)):
        enabled = {guard for guard, keep in zip(guards, mask) if keep}
        active = [
            (sugared, indent)
            for sugared, indent, scopes in frags
            if all(guard in enabled for guard in scopes)
        ]
        if active:
            worlds.append(world_indents(active))
    return tuple(map(min, zip(*worlds))) if worlds else (0, 0)


def strip_indent(line, count):
    return expand_tabs(line[min(count, lead_ws(line)) :])


def strip_line_indent(line, count):
    if count <= 0 or not line or line[0] not in (" ", "\t"):
        return expand_tabs(line)
    rest = line[1:]
    spaces = len(rest) - len(rest.lstrip(" "))
    return expand_tabs(rest[min(count - 1, spaces) :])


def value_has_fence(value, state, strip):
    for line in re.split(r"\r\n|\r|\n", value):
        body = " " + strip_indent(line, strip)
        if not state["html"] and state["raw"] is None and FENCE_START.match(body):
            return True
        if doc_line(body, state):
            return True
    return False


def decode_escape(match):
    hex_digits, unicode_digits, continuation, simple = match.group(1, 2, 3, 4)
    if hex_digits:
        return chr(int(hex_digits, 16))
    if unicode_digits:
        return chr(int(unicode_digits.replace("_", ""), 16))
    if continuation is not None:
        return ""
    return SIMPLE_ESCAPE.get(simple, match.group(0))


def plain_value(literal):
    return STRING_ESCAPE.sub(decode_escape, literal[1:-1])


def raw_value(literal, prefix):
    hashes = literal.index('"') - prefix
    return literal[hashes + prefix + 1 : len(literal) - hashes - 1]


def block_margin_prefix(lines):
    if not lines:
        return None
    start = 0 if lines[0].lstrip().startswith("*") else 1
    end = len(lines)
    while start < end and not lines[start].strip():
        start += 1
    while end > start and not lines[end - 1].strip():
        end -= 1
    considered = lines[start:end]
    if not considered:
        return None
    column = None
    for line in considered:
        starred = None
        for index, char in enumerate(line):
            if (column is not None and index > column) or char not in "* \t":
                return None
            if char == "*":
                starred = index
                break
        if starred is None or (column is not None and starred != column):
            return None
        column = starred
    return considered[0][:column]


def block_doc_lines(lines):
    if len(lines) < 2:
        return lines
    start = 1 if all(char == "*" for char in lines[0]) else 0
    end = len(lines)
    if end > start and lines[end - 1] != "" and all(char == "*" for char in lines[end - 1]):
        end -= 1
    if start or end != len(lines):
        lines = lines[start:end]
    prefix = block_margin_prefix(lines)
    if prefix is None:
        return lines
    trimmed = []
    for line in lines:
        if line.startswith(prefix):
            line = line[len(prefix) :]
            if line == "*" or line.startswith("* ") or line.startswith("**"):
                line = line[1:]
        trimmed.append(line)
    return trimmed


def doc_content(body):
    text = line_indent_text(body)
    return text[1:] if body[:1] in (" ", "\t") else text


def is_prose(content):
    if footnote := FOOTNOTE_DEF.match(content):
        content = content[footnote.end() :]
    if THEMATIC_BREAK.match(content):
        return False
    while marker := LIST_MARK.match(content):
        content = content[marker.end() :]
        if THEMATIC_BREAK.match(content):
            return False
    if not content.strip() or NON_PROSE.match(content):
        return False
    return re.match(r"[ \t]*" + FENCE_OPEN, content) is None


def raw_end(opener):
    if opener.group(1):
        return f"</{opener.group(1).lower()}>"
    return RAW_END.get(opener.group().lstrip(" ").lower(), ">")


def table_cells(row):
    row = row.strip()
    pipes = TABLE_PIPE.findall(row)
    if not pipes:
        return None
    edges = row.startswith("|") + (len(row) > 1 and TABLE_PIPE.match(row, len(row) - 1) is not None)
    return len(pipes) + 1 - edges


def table_head(depth, text):
    cells = table_cells(text)
    return None if cells is None else (depth, cells)


def table_breaks(text):
    rest = text.lstrip(" \t")
    return bool(TABLE_BREAK.match(rest) or THEMATIC_BREAK.match(rest) or RAW_OPEN.match(rest) or HTML_BLOCK6.match(rest))


def item_column(item, text):
    if item.end() == len(text) or lead_ws(text[item.end(1) :]) > 4:
        return item.end(1) + 1
    return item.end()


def item_quote(rel, pos, marks, prose):
    sub = rel[pos:]
    item = LIST_ITEM.match(sub)
    if item is None or item.end() == len(sub) or lead_ws(sub) - (marks[-1][1] if marks else 0) >= 4:
        return None
    ordered = ORDERED_LEAD.match(sub)
    if prose and ordered is not None and int(ordered.group(1)) != 1:
        return None
    column = item_column(item, sub)
    quote = SINGLE_QUOTE.match(rel, pos + column)
    return None if quote is None else (quote, column)


def split_quote(rel, lists, limit=None, prose=None):
    depth = 0
    pos = 0
    nested = False
    parents = ()
    fresh = None
    while True:
        present = tuple(mark for mark in lists if mark[0] == depth)
        if depth == limit:
            return depth, pos, nested, parents + present, fresh
        indent = lead_ws(rel[pos:])
        marks = tuple(mark for mark in present if mark[1] <= indent)
        if limit is not None and len(marks) < len(present):
            return depth, pos, nested, parents + present, fresh
        quote = next(
            (match for _, column in reversed(marks)
             if (match := SINGLE_QUOTE.match(rel, pos + column))),
            None,
        )
        if quote is not None:
            parents += marks
            nested = True
        elif limit is None and (opened := item_quote(rel, pos, marks, prose == depth)):
            quote, column = opened
            parents += (*marks, (depth, column))
            nested = True
            fresh = depth if fresh is None else fresh
        else:
            quote = SINGLE_QUOTE.match(rel, pos)
            if quote is None:
                return depth, pos, nested, parents + present, fresh
            if len(marks) < len(present) and fresh is None:
                fresh = depth
        pos = quote.end()
        depth += 1


def close_blocks(state, level):
    for key in ("prose", "table"):
        if state[key] is not None and state[key] >= level:
            state[key] = None
    for key in ("footnote", "table_head"):
        if state[key] is not None and state[key][0] >= level:
            state[key] = None


def html_block_line(rel, state):
    depth, pos, _, lists, _ = split_quote(rel, state["lists"], state["depth"])
    text = rel[pos:]
    if depth != state["depth"] or (state["item"] is not None and text.strip() and lead_ws(text) < state["item"]):
        state["html"] = False
        state["raw"] = None
        state["item"] = None
        return False
    state["lists"] = lists
    if state["html"]:
        state["html"] = bool(text.strip())
    elif state["raw"] in text.lower():
        state["raw"] = None
    if not state["html"] and state["raw"] is None:
        state["item"] = None
    return True


def doc_line(body, state, block=False):
    rel = body if block else doc_content(body)
    closed_lists = state["raw"] is not None or (state["html"] and state["item"] is not None)
    if (state["html"] or state["raw"] is not None) and html_block_line(rel, state):
        return False
    depth, pos, nested, lists, fresh = split_quote(rel, state["lists"], prose=state["prose"])
    state["lists"] = lists
    text = rel[pos:]
    indent = len(text) - len(text.lstrip(" "))
    if fresh is not None:
        close_blocks(state, fresh)
    if closed_lists and depth > state["depth"]:
        state["lists"] = tuple(mark for mark in lists if mark[0] < depth)
    if state["footnote"] is not None and depth != state["footnote"][0]:
        state["footnote"] = None
    if state["table"] is not None and depth != state["table"]:
        state["table"] = None
    if state["table_head"] is not None and depth != state["table_head"][0]:
        state["table_head"] = None
    if not text.strip():
        state["prose"] = None
        state["table"] = None
        state["table_head"] = None
        state["lists"] = tuple(mark for mark in state["lists"] if mark != state["empty"])
        state["empty"] = None
        return False
    state["empty"] = None
    if state["table"] == depth:
        if not table_breaks(text):
            return False
        state["table"] = None
    parents = tuple(mark for mark in state["lists"] if mark[0] < depth)
    current = tuple(mark for mark in state["lists"] if mark[0] == depth)
    within = tuple(mark for mark in current if mark[1] <= indent)
    list_col = within[-1][1] if within else 0
    if FOOTNOTE_DEF.match(text) and indent - list_col < 4:
        state["footnote"] = (depth, list_col)
    elif state["footnote"] is not None and (
        depth != state["footnote"][0]
        or (indent - state["footnote"][1] < 4 and not (state["prose"] is not None and is_prose(text)))
    ):
        state["footnote"] = None
        state["prose"] = None
    if THEMATIC_BREAK.match(text[list_col:]):
        state["lists"] = parents + within
        state["prose"] = None
        state["table"] = None
        state["table_head"] = None
        if state["footnote"] is not None and indent - state["footnote"][1] < 4:
            state["footnote"] = None
        return False
    prose_depth = state["prose"]
    continued = prose_depth is not None and depth <= prose_depth
    paragraph = continued and depth == prose_depth and len(within) == len(current)
    if paragraph and SETEXT_DASH.match(text[list_col:]):
        state["lists"] = parents + within
        state["prose"] = None
        state["table_head"] = None
        return False
    ordered = ORDERED_LEAD.match(text)
    ordered_continuation = paragraph and ordered is not None and int(ordered.group(1)) != 1
    item = LIST_ITEM.match(text) if indent - list_col < 4 else None
    if item and item.end() == len(text):
        if paragraph or ordered_continuation:
            item = None
        else:
            state["empty"] = (depth, item_column(item, text))
            state["lists"] = (*parents, *within, state["empty"])
            state["prose"] = None
            state["table_head"] = None
            return False
    item_end = item_column(item, text) if item else None
    opener = text[item_end:] if item else text[list_col:]
    if ordered_continuation:
        item = None
        item_end = None
        opener = text
    if item and not ordered_continuation:
        state["lists"] = (*parents, *within, (depth, item_end))
        state["prose"] = depth
    elif len(within) < len(current) and (
        not continued
        or not is_prose(text)
        or RAW_OPEN.match(opener)
        or HTML_BLOCK6.match(opener)
        or (HTML_BLOCK7.match(opener) and (item is not None or state["prose"] is None or (prose_depth is not None and depth > prose_depth)))
    ):
        state["lists"] = parents + within
    item_col = item_end if item else list_col or None
    if item and any(code.match(text) for code in (LIST_CODE, NESTED_LIST_CODE, TASK_CODE)):
        state["prose"] = None
        return True
    if match := RAW_OPEN.match(opener):
        end = raw_end(match)
        state["prose"] = None
        state["table"] = None
        state["table_head"] = None
        if state["footnote"] is not None and indent - state["footnote"][1] < 4:
            state["footnote"] = None
        if end not in opener[match.end() :].lower():
            state["raw"] = end
            state["depth"] = depth
            state["item"] = item_col
        return False
    if HTML_BLOCK6.match(opener) or (HTML_BLOCK7.match(opener) and (item is not None or state["prose"] is None or (prose_depth is not None and depth > prose_depth))):
        state["html"] = True
        state["prose"] = None
        state["table"] = None
        state["table_head"] = None
        if state["footnote"] is not None and indent - state["footnote"][1] < 4:
            state["footnote"] = None
        state["depth"] = depth
        state["item"] = item_col
        return False
    head = state["table_head"]
    if item is None and head is not None and head[0] == depth and TABLE_DELIM.match(opener) and table_cells(opener) == head[1]:
        state["table"] = depth
        state["table_head"] = None
        state["prose"] = None
        return False
    if nested:
        indented = indent >= 4
    elif item is not None:
        indented = LINE_INDENT.match(text[list_col:]) is not None
    else:
        indented = (ATTR_INDENT.match(body) if block else LINE_INDENT.match(line_indent_text(body))) is not None and (
            item_col is None or indent - item_col >= 4
        )
    footnote = state["footnote"]
    footnote_prose = footnote is not None and footnote[0] == depth and 4 <= indent - footnote[1] < 8
    if footnote_prose:
        continuation = text[footnote[1] + 4 :]
        state["prose"] = None
        if FENCE_START.match(continuation):
            return True
        quote = SINGLE_QUOTE.match(continuation)
        has_container = quote or (lead_ws(continuation) < 4 and LIST_ITEM.match(continuation))
        if not has_container:
            return False
        nested = new_doc_state(state["id"])
        found = doc_line(continuation, nested, block=True)
        if quote and nested["prose"] is not None:
            state["prose"] = depth + nested["prose"]
        return found
    lazy = continued and item is None
    if (block and FENCE_START.match(text)) or (indented and not lazy) or (LINE_FENCE.match(body) and not ordered_continuation and not (lazy and indented)):
        state["prose"] = None
        return True
    setext = state["prose"] == depth and EQ_UNDERLINE.match(text) is not None
    prose = is_prose(text)
    if setext:
        state["prose"] = None
        state["table_head"] = None
    elif continued and prose:
        state["table_head"] = table_head(depth, opener)
    else:
        state["prose"] = depth if (continued and indented) or prose else None
        state["table_head"] = table_head(depth, opener) if prose else None
    return False


def doc_findings(src):
    frags = defaultdict(list)
    for _ in scan_docs(src, frags):
        pass
    margins = {item: item_indents(parts) for item, parts in frags.items()}
    yield from scan_docs(src, frags, margins)


def guard_branches(decisions, scopes):
    known = dict(decisions)
    active = list(decisions)
    for guard in scopes:
        if guard not in known:
            yield False, (*active, (guard, False))
            active.append((guard, True))
        elif not known[guard]:
            yield False, tuple(active)
            return
    yield True, tuple(active)


def advance_doc_states(states, scan, scopes, last, index):
    next_states = {}
    found = False
    for (_, decisions), state in states.items():
        for enabled, assigned in guard_branches(decisions, scopes):
            updated = state.copy() if scopes else state
            if enabled and scan(updated):
                found = True
            remaining = tuple(sorted((guard, value) for guard, value in assigned if last[guard] > index))
            next_states[(tuple(updated.values()), remaining)] = updated
    return next_states, found


def scan_docs(src, frags, margins=None):
    counting = margins is None
    ids = itertools.count()
    i = 0
    attr_depth = 0
    attr_name = ""
    paren = 0
    bracket = 0
    brace = 0
    cfg_open = None
    cfg_args = []
    doc_paren = 0
    doc_bracket = 0
    doc_brace = 0
    doc_value = False
    doc_guards = ()
    doc_state = new_doc_state(next(ids))
    active_item = None
    fragment_index = 0
    last_guard_use = {}
    states = {}
    doc_parts = []
    doc_start = None

    def scan_fragment(scan, scopes=()):
        nonlocal active_item, fragment_index, last_guard_use, states
        if active_item != doc_state["id"]:
            active_item = doc_state["id"]
            fragment_index = 0
            last_guard_use = {
                guard: index
                for index, (_, _, guards) in enumerate(frags[active_item])
                for guard in guards
            }
            initial = doc_state.copy()
            states = {(tuple(initial.values()), ()): initial}
        states, found = advance_doc_states(states, scan, scopes, last_guard_use, fragment_index)
        fragment_index += 1
        if len(states) > MAX_DOC_STATES:
            raise TooManyDocStates(active_item)
        return found

    while i <= len(src):
        if doc_start is not None and (not doc_value or i == len(src)):
            value = "".join(doc_parts)
            if counting:
                frags[doc_state["id"]].append((False, fragment_indent(re.split(r"\r\n|\r|\n", value)), doc_guards))
            elif scan_fragment(lambda state: value_has_fence(value, state, margins[doc_state["id"]][1]), doc_guards):
                yield doc_start
            doc_parts = []
            doc_start = None
        if i == len(src):
            break
        c = src[i]
        if src.startswith("//", i):
            k = src.find("\n", i)
            end = len(src) if k < 0 else k
            if LINE_DOC.match(src, i):
                doc_state = doc_state_for(doc_state, "inner" if src.startswith("//!", i) else "outer", ids)
                text = src[i + 3 : end]
                if counting:
                    frags[doc_state["id"]].append((True, fragment_indent([text]), ()))
                elif scan_fragment(lambda state: doc_line(" " + strip_line_indent(text, margins[doc_state["id"]][0]), state)):
                    yield i
            i = end
        elif src.startswith("/*", i):
            end = block_end(src, i)
            if DOC_OPEN.match(src, i):
                doc_state = doc_state_for(doc_state, "inner" if src.startswith("/*!", i) else "outer", ids)
                lines = block_doc_lines(NEWLINE.split(src[i + 3 : end - 2]))
                if counting:
                    frags[doc_state["id"]].append((True, fragment_indent(lines), ()))
                else:
                    indent = margins[doc_state["id"]][0]
                    lines = [strip_indent(line, indent) for line in lines]
                    if scan_fragment(lambda state: any(doc_line(line, state, block=True) for line in lines)):
                        yield i
            i = end
        elif c == '"':
            end = skip_string(src, i)
            if doc_value:
                if not doc_parts:
                    doc_start = i
                doc_parts.append(plain_value(src[i:end]))
            i = end
        elif c == "'":
            j = skip_char(src, i)
            if doc_value:
                yield i
            i = i + 1 if j is None else j
        elif doc_value and c.isdigit():
            yield i
            i = NUMBER.match(src, i).end()
        elif c == "#" and (j := attr_open(src, i)) is not None:
            attr_kind_pos = skip_trivia(src, i + 1)
            attr_kind = "inner" if src.startswith("!", attr_kind_pos) else "outer"
            doc_state = doc_state_for(doc_state, attr_kind, ids)
            attr_depth = 1
            paren = 0
            bracket = 0
            brace = 0
            cfg_open = None
            cfg_args = []
            k = skip_trivia(src, j)
            k += 2 if src.startswith("r#", k) else 0
            name = IDENT.match(src, k)
            attr_name = name.group() if name else ""
            i = j
        elif c == "[":
            if attr_depth:
                attr_depth += 1
                bracket += 1
            i += 1
        elif c == "]":
            if attr_depth:
                attr_depth -= 1
                if bracket:
                    bracket -= 1
            doc_value = doc_value and attr_depth > 0 and bracket >= doc_bracket
            i += 1
        elif c in "(),":
            if attr_depth and c == "(":
                paren += 1
                if i == cfg_open:
                    cfg_args.append((paren, False, i))
                    cfg_open = None
            elif attr_depth and c == ")":
                if cfg_args and paren == cfg_args[-1][0]:
                    cfg_args.pop()
                paren -= 1
                doc_value = doc_value and paren >= doc_paren
            elif attr_depth and c == ",":
                nested = paren > doc_paren or bracket > doc_bracket or brace > doc_brace
                doc_value = doc_value and nested
                if cfg_args and paren == cfg_args[-1][0] and not bracket and not brace:
                    cfg_args[-1] = (paren, True, cfg_args[-1][2])
            elif c == ",":
                doc_state = new_doc_state(next(ids))
            i += 1
        elif m := IDENT.match(src, i):
            if not attr_depth:
                doc_state = new_doc_state(next(ids))
            word = m.group()
            j = i + len(word)
            cfg_meta = bool(cfg_args and cfg_args[-1][:2] == (paren, True))
            if word in RAW_PREFIX and j < len(src) and src[j] in '#"':
                end = skip_raw(src, j - 1)
                if end is None:
                    i = j
                else:
                    if doc_value:
                        if not doc_parts:
                            doc_start = i
                        doc_parts.append(raw_value(src[i:end], len(word)))
                    i = end
            elif word in BYTE_PREFIX and j < len(src) and src[j] == '"':
                i = skip_string(src, j)
            elif doc_value and (word in ("true", "false") or (src.startswith("!", skip_trivia(src, j)) and word != "concat")):
                yield i
                i = j
            else:
                if word == "cfg_attr" and (cfg_meta or (attr_name == "cfg_attr" and paren == 0)):
                    k = skip_trivia(src, j)
                    if src.startswith("(", k):
                        cfg_open = k
                elif word == "doc" and (cfg_meta or (attr_name == "doc" and paren == 0)):
                    k = skip_trivia(src, j)
                    if DOC_INCLUDE.match(src, k):
                        yield i
                    elif DOC_EQ.match(src, k):
                        doc_value = True
                        doc_guards = tuple(guard for _, _, guard in cfg_args) if cfg_meta else ()
                        doc_paren = paren
                        doc_bracket = bracket
                        doc_brace = brace
                        doc_start = i
                i = j
        else:
            if attr_depth and c == "{":
                brace += 1
            elif attr_depth and c == "}":
                if brace:
                    brace -= 1
                doc_value = doc_value and brace >= doc_brace
            elif c in ";{}" and not attr_depth:
                doc_state = new_doc_state(next(ids))
            i += 1


def rust_sources():
    return sorted(p for p in Path("crates").rglob("*.rs") if "src" in p.parts)


def strip_shebang(src):
    src = src.removeprefix("\ufeff")
    if src.startswith("#!") and attr_open(src, 0) is None:
        first, newline, rest = src.partition("\n")
        return newline + rest
    return src


def main(args):
    paths = [Path(a) for a in args] or rust_sources()
    bad = 0
    for path in paths:
        try:
            src = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            print(f"{path}: not valid UTF-8; cannot scan for doctests")
            bad += 1
            continue
        if not any(hint in src for hint in DOC_HINT):
            continue
        src = strip_shebang(src)
        try:
            for pos in doc_findings(src):
                line = src.count("\n", 0, pos) + 1
                print(f"{path}:{line}: doctest form in a doc comment or doc attribute")
                bad += 1
        except TooManyDocStates:
            print(f"{path}: too many possible conditional documentation states")
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
