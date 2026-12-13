type Token = { kind: "id" | "punct" | "other"; text: string };

const DENIED_MEMBERS = /^(?:some|every|filter|find|findIndex|map|flatMap|reduce|includes|indexOf|forEach|sort|slice|join|split|replace|test|match|call|apply|bind)$/;
const GLOBAL_CALLEES = new Set(["console", "Date"]);

function tokenize(program: string): Token[] {
  const tokens: Token[] = [];
  const pattern = /\s*(?:(\.\.\.|=>)|([A-Za-z_$][\w$]*)|([(){},:;=.])|(\S))/y;
  for (;;) {
    const match = pattern.exec(program);
    if (match === null || match[0] === "") break;
    if (match[1] !== undefined) tokens.push({ kind: "punct", text: match[1] });
    else if (match[2] !== undefined) tokens.push({ kind: "id", text: match[2] });
    else if (match[3] !== undefined) tokens.push({ kind: "punct", text: match[3] });
    else tokens.push({ kind: "other", text: match[4]! });
  }
  return tokens;
}

class Parser {
  private position = 0;
  private readonly primitiveRoots: Set<string>;
  constructor(private readonly tokens: Token[], private readonly imported: Set<string>) {
    this.primitiveRoots = new Set(imported);
  }

  private peek(offset = 0): Token | undefined {
    return this.tokens[this.position + offset];
  }

  private take(): Token {
    const token = this.tokens[this.position];
    if (token === undefined) throw new Error("the program ended inside an expression");
    this.position += 1;
    return token;
  }

  private expect(text: string): void {
    const token = this.take();
    if (token.text !== text) throw new Error(`expected ${text} but found ${token.text}`);
  }

  private identifier(): string {
    const token = this.take();
    if (token.kind !== "id") throw new Error(`expected a name but found ${token.text}`);
    return token.text;
  }

  atEnd(): boolean {
    return this.position >= this.tokens.length;
  }

  program(): void {
    this.expect("export");
    this.expect("function");
    this.identifier();
    this.expect("(");
    const scope = new Set<string>(this.imported);
    while (this.peek()?.text !== ")") {
      const name = this.identifier();
      scope.add(name);
      this.primitiveRoots.add(name);
      if (this.peek()?.text === "=") {
        this.take();
        this.reference(scope);
      }
      if (this.peek()?.text === ",") this.take();
    }
    this.expect(")");
    this.expect("{");
    while (this.peek()?.text !== "return") this.statement(scope);
    this.expect("return");
    this.objectLiteral(scope);
    this.expect(";");
    this.expect("}");
  }

  private statement(scope: Set<string>): void {
    if (this.peek()?.text === "const") {
      this.take();
      const name = this.identifier();
      this.expect("=");
      this.value(scope);
      this.expect(";");
      scope.add(name);
      return;
    }
    this.call(scope);
    this.expect(";");
  }

  private value(scope: Set<string>): void {
    if (this.isArrow()) this.arrow(scope);
    else this.expression(scope);
  }

  private isArrow(): boolean {
    let offset = this.peek()?.text === "async" ? 1 : 0;
    if (this.peek(offset)?.text !== "(") return false;
    while (this.peek(offset) !== undefined && this.peek(offset)!.text !== ")") offset += 1;
    return this.peek(offset + 1)?.text === "=>";
  }

  private arrow(scope: Set<string>): void {
    if (this.peek()?.text === "async") this.take();
    this.expect("(");
    const inner = new Set(scope);
    while (this.peek()?.text !== ")") {
      inner.add(this.identifier());
      if (this.peek()?.text === ",") this.take();
    }
    this.expect(")");
    this.expect("=>");
    if (this.peek()?.text === "void") this.take();
    if (!this.isCall()) throw new Error("an arrow must only forward to one call");
    this.call(inner);
  }

  private isCall(): boolean {
    let offset = this.peek()?.text === "await" ? 1 : 0;
    if (this.peek(offset)?.kind !== "id") return false;
    offset += 1;
    while (this.peek(offset)?.text === "." && this.peek(offset + 1)?.kind === "id") offset += 2;
    return this.peek(offset)?.text === "(";
  }

  private chain(scope: Set<string>, callee: boolean): string {
    const root = this.identifier();
    const allowed = scope.has(root) || (callee && GLOBAL_CALLEES.has(root));
    if (!allowed) throw new Error(`${root} is neither a parameter, a local, an import nor an allowed global`);
    let text = root;
    while (this.peek()?.text === ".") {
      this.take();
      const member = this.identifier();
      if (DENIED_MEMBERS.test(member)) throw new Error(`the member ${member} is an array or string predicate`);
      text = `${text}.${member}`;
    }
    return text;
  }

  private call(scope: Set<string>): void {
    if (this.peek()?.text === "await") this.take();
    const callee = this.chain(scope, true);
    const root = callee.split(".")[0]!;
    if (!this.primitiveRoots.has(root) && !GLOBAL_CALLEES.has(root)) throw new Error(`${callee} is not a call of a primitive`);
    this.expect("(");
    while (this.peek()?.text !== ")") {
      this.expression(scope);
      if (this.peek()?.text === ",") this.take();
    }
    this.expect(")");
  }

  private reference(scope: Set<string>): void {
    this.chain(scope, false);
  }

  private expression(scope: Set<string>): void {
    if (this.peek()?.text === "{") {
      this.objectLiteral(scope);
      return;
    }
    if (this.isCall()) {
      this.call(scope);
      return;
    }
    if (this.peek()?.text === "await") this.take();
    this.reference(scope);
  }

  private objectLiteral(scope: Set<string>): void {
    this.expect("{");
    while (this.peek()?.text !== "}") {
      if (this.peek()?.text === "...") {
        this.take();
        this.expression(scope);
      } else {
        const key = this.identifier();
        if (this.peek()?.text === ":") {
          this.take();
          this.value(scope);
        } else if (!scope.has(key)) throw new Error(`the shorthand ${key} is not a binding`);
      }
      if (this.peek()?.text === ",") this.take();
      else if (this.peek()?.text !== "}") throw new Error(`expected , or } but found ${this.peek()?.text}`);
    }
    this.expect("}");
  }
}

export function adapterShapeProblems(source: string): string[] {
  const program = new Bun.Transpiler({ loader: "ts" }).transformSync(source);
  const imported = new Set<string>();
  const body: string[] = [];
  for (const line of program.split("\n")) {
    if (!/^import\b/.test(line)) {
      body.push(line);
      continue;
    }
    const named = /import\s*\{([^}]*)\}/.exec(line);
    for (const part of named === null ? [] : named[1]!.split(",")) imported.add(part.split(/\s+as\s+/).pop()!.trim());
    const namespace = /import\s*\*\s*as\s+([\w$]+)/.exec(line);
    if (namespace !== null) imported.add(namespace[1]!);
  }
  const parser = new Parser(tokenize(body.join("\n")), imported);
  try {
    parser.program();
    return parser.atEnd() ? [] : ["the program has more than one top-level statement"];
  } catch (error) {
    return [error instanceof Error ? error.message : String(error)];
  }
}
