type Token = { kind: "id" | "punct" | "literal"; text: string };

const REGEX_AFTER = new Set(["(", ",", "=", ":", "[", "!", "&", "|", "?", "{", "}", ";", "return", "typeof", "=>"]);
const OPEN = new Set(["(", "[", "{"]);
const CLOSE = new Set([")", "]", "}"]);

function skipString(source: string, start: number): number {
  const quote = source[start]!;
  let index = start + 1;
  while (index < source.length && source[index] !== quote) index += source[index] === "\\" ? 2 : 1;
  return index + 1;
}

function skipTemplate(source: string, start: number): number {
  let index = start + 1;
  while (index < source.length && source[index] !== "`") {
    if (source[index] === "\\") {
      index += 2;
    } else if (source[index] === "$" && source[index + 1] === "{") {
      let depth = 1;
      index += 2;
      while (index < source.length && depth > 0) {
        const char = source[index]!;
        if (char === "`") index = skipTemplate(source, index);
        else if (char === '"' || char === "'") index = skipString(source, index);
        else {
          if (char === "{") depth += 1;
          if (char === "}") depth -= 1;
          index += 1;
        }
      }
    } else {
      index += 1;
    }
  }
  return index + 1;
}

function skipRegex(source: string, start: number): number {
  let index = start + 1;
  let inClass = false;
  while (index < source.length && (inClass || source[index] !== "/")) {
    if (source[index] === "\\") index += 1;
    else if (source[index] === "[") inClass = true;
    else if (source[index] === "]") inClass = false;
    index += 1;
  }
  index += 1;
  while (/[a-z]/.test(source[index] ?? "")) index += 1;
  return index;
}

function tokenize(source: string): Token[] {
  const tokens: Token[] = [];
  let index = 0;
  while (index < source.length) {
    const char = source[index]!;
    const previous = tokens[tokens.length - 1];
    if (/\s/.test(char)) {
      index += 1;
    } else if (source.startsWith("//", index)) {
      index = source.indexOf("\n", index);
      if (index === -1) break;
    } else if (source.startsWith("/*", index)) {
      index = source.indexOf("*/", index) + 2;
    } else if (char === '"' || char === "'") {
      const end = skipString(source, index);
      tokens.push({ kind: "literal", text: source.slice(index, end) });
      index = end;
    } else if (char === "`") {
      const end = skipTemplate(source, index);
      tokens.push({ kind: "literal", text: source.slice(index, end) });
      index = end;
    } else if (char === "/" && (previous === undefined || (previous.kind !== "literal" && REGEX_AFTER.has(previous.text)))) {
      const end = skipRegex(source, index);
      tokens.push({ kind: "literal", text: source.slice(index, end) });
      index = end;
    } else if (/[A-Za-z_$]/.test(char)) {
      const match = /[\w$]+/y;
      match.lastIndex = index;
      const text = match.exec(source)![0];
      tokens.push({ kind: "id", text });
      index += text.length;
    } else if (/\d/.test(char)) {
      const match = /[\w.]+/y;
      match.lastIndex = index;
      const text = match.exec(source)![0];
      tokens.push({ kind: "literal", text });
      index += text.length;
    } else if (source.startsWith("=>", index) || source.startsWith("...", index)) {
      const text = source.startsWith("=>", index) ? "=>" : "...";
      tokens.push({ kind: "punct", text });
      index += text.length;
    } else {
      tokens.push({ kind: "punct", text: char });
      index += 1;
    }
  }
  return tokens;
}

function closingOf(tokens: Token[], open: number): number {
  let depth = 0;
  for (let index = open; index < tokens.length; index++) {
    const text = tokens[index]!.kind === "punct" ? tokens[index]!.text : "";
    if (OPEN.has(text)) depth += 1;
    if (CLOSE.has(text)) depth -= 1;
    if (depth === 0) return index;
  }
  return -1;
}

function decisionCall(tokens: Token[], start: number, end: number, decisions: Set<string>): number | null {
  const name = tokens[start];
  if (start >= end || name?.kind !== "id" || !decisions.has(name.text) || tokens[start + 1]?.text !== "(") return null;
  const close = closingOf(tokens, start + 1);
  if (close === -1 || close >= end) return null;
  if (name.text !== "withValue") return close + 1;
  const inner = decisionCall(tokens, start + 2, close, decisions);
  return inner !== null && tokens[inner]?.text === "," ? close + 1 : null;
}

function returnedExpressions(tokens: Token[], start: number, end: number): Array<[number, number]> {
  if (tokens[start]?.text !== "{") return [[start, end]];
  const found: Array<[number, number]> = [];
  for (let index = start; index < end; index++) {
    if (tokens[index]!.kind !== "id" || tokens[index]!.text !== "return") continue;
    let depth = 0;
    let stop = index + 1;
    while (stop < end) {
      const text = tokens[stop]!.kind === "punct" ? tokens[stop]!.text : "";
      if (OPEN.has(text)) depth += 1;
      if (CLOSE.has(text)) depth -= 1;
      if (depth < 0 || (depth === 0 && text === ";")) break;
      stop += 1;
    }
    found.push([index + 1, stop]);
  }
  return found;
}

function probeBody(tokens: Token[], callOpen: number): { start: number; end: number } | null {
  const callClose = closingOf(tokens, callOpen);
  const options = tokens[callOpen + 1];
  if (options?.text !== "{") return null;
  const objectClose = closingOf(tokens, callOpen + 1);
  let depth = 0;
  const probes: number[] = [];
  for (let index = callOpen + 1; index < Math.min(objectClose, callClose); index++) {
    const text = tokens[index]!.kind === "punct" ? tokens[index]!.text : "";
    if (OPEN.has(text)) depth += 1;
    if (CLOSE.has(text)) depth -= 1;
    if (depth === 1 && tokens[index]!.text === "probe" && tokens[index]!.kind === "id" && tokens[index + 1]?.text === ":") probes.push(index + 2);
    if (depth === 1 && tokens[index]!.text === "...") return null;
  }
  if (probes.length !== 1) return null;
  let cursor = probes[0]!;
  if (tokens[cursor]?.text === "async") cursor += 1;
  if (tokens[cursor]?.text !== "(" || tokens[closingOf(tokens, cursor) + 1]?.text !== "=>") return null;
  const bodyStart = closingOf(tokens, cursor) + 2;
  if (tokens[bodyStart]?.text === "{") return { start: bodyStart, end: closingOf(tokens, bodyStart) };
  let depth2 = 0;
  let bodyEnd = bodyStart;
  while (bodyEnd < objectClose) {
    const text = tokens[bodyEnd]!.kind === "punct" ? tokens[bodyEnd]!.text : "";
    if (OPEN.has(text)) depth2 += 1;
    if (CLOSE.has(text)) depth2 -= 1;
    if (depth2 < 0 || (depth2 === 0 && text === ",")) break;
    bodyEnd += 1;
  }
  return { start: bodyStart, end: bodyEnd };
}

export function probeSites(source: string, decisions: Set<string>, options: { owner: boolean } = { owner: false }): { sites: number; problems: string[] } {
  const tokens = tokenize(new Bun.Transpiler({ loader: "ts" }).transformSync(source));
  const problems: string[] = [];
  const waiters = new Set(["waitFor"]);
  const declarations = ["const", "let", "var"];
  const isWaiter = (index: number): boolean => tokens[index]?.kind === "id" && (tokens[index]!.text === "waitOn" ? tokens[index + 1]?.text === "(" : waiters.has(tokens[index]!.text));
  for (let grown = true; grown; ) {
    grown = false;
    tokens.forEach((token, index) => {
      if (token.kind !== "id" || waiters.has(token.text) || !["=", ":"].includes(tokens[index + 1]?.text ?? "") || !isWaiter(index + 2)) return;
      waiters.add(token.text);
      grown = true;
    });
  }
  tokens.forEach((token, index) => {
    if (options.owner || token.kind !== "id" || !decisions.has(token.text)) return;
    let depth = 0;
    let open = index;
    while (open >= 0 && depth >= 0) {
      open -= 1;
      const text = tokens[open]?.kind === "punct" ? tokens[open]!.text : "";
      if (CLOSE.has(text)) depth += 1;
      if (OPEN.has(text)) depth -= 1;
    }
    const destructured = open >= 0 && declarations.includes(tokens[open - 1]?.text ?? "");
    const declared = tokens[index - 1]?.text === "function" || declarations.includes(tokens[index - 1]?.text ?? "");
    if (declared || destructured) problems.push(`${token.text} is declared outside decisions.ts`);
  });
  let sites = 0;
  tokens.forEach((token, index) => {
    if (token.kind !== "id" || !waiters.has(token.text) || tokens[index + 1]?.text !== "(" || tokens[index - 1]?.text === "function") return;
    sites += 1;
    const body = probeBody(tokens, index + 1);
    if (body === null) {
      problems.push(`waitFor call ${sites} has no single probe written as an arrow function`);
      return;
    }
    const returns = returnedExpressions(tokens, body.start, body.end);
    if (returns.length === 0) problems.push(`waitFor call ${sites} has a probe that returns nothing`);
    for (const [from, to] of returns) {
      if (decisionCall(tokens, from, to, decisions) !== to) problems.push(`waitFor call ${sites} has a probe that returns something other than one call of a decisions.ts decision: ${tokens.slice(from, Math.min(to, from + 6)).map((entry) => entry.text).join(" ")}`);
    }
  });
  return { sites, problems };
}
