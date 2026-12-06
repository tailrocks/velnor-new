import { dirname, join } from "node:path";

const here: string = dirname(import.meta.path);

const platforms = [
  { label: "macOS-arm", archive: "aarch64-apple-darwin", sha256: "a" },
  { label: "macOS-Intel", archive: "x86_64-apple-darwin", sha256: "b" },
  { label: "Linux-arm", archive: "aarch64-unknown-linux-musl", sha256: "c" },
  { label: "Linux-Intel", archive: "x86_64-unknown-linux-musl", sha256: "d" },
] as const;

const formulas = [
  { name: "taskrock", version: "0.4.1" },
  { name: "velnor-gen", version: "0.1.118" },
] as const;

const expected: string[] = formulas.flatMap((formula) =>
  platforms.map(
    (platform) =>
      `ok ${formula.name} ${platform.label} ${formula.version} ${formula.name}-${platform.archive}.tar.gz ${platform.sha256.repeat(64)}`,
  ),
);

const program = `
platforms = [
  [:macos, :arm, "macOS-arm"],
  [:macos, :intel, "macOS-Intel"],
  [:linux, :arm, "Linux-arm"],
  [:linux, :intel, "Linux-Intel"],
]
ARGV.each do |argument|
  path = Pathname(argument)
  name = path.basename(".rb").to_s
  platforms.each do |os, arch, label|
    Homebrew::SimulateSystem.with(os: os, arch: arch) do
      stable = Formulary::FormulaLoader.new(name, path).get_formula(:stable).stable
      puts ["ok", name, label, stable.version, File.basename(stable.url), stable.checksum.hexdigest].join(" ")
    end
  end
end
`;

const paths: string[] = formulas.map((formula) =>
  join(here, "Formula", `${formula.name}.rb`),
);

const child = Bun.spawnSync(["brew", "ruby", "-e", program, "--", ...paths], {
  stdout: "pipe",
  stderr: "pipe",
});

const stdout: string = child.stdout.toString();
const stderr: string = child.stderr.toString();

if (child.exitCode !== 0) {
  console.error(stderr);
  process.exit(1);
}

const rows: string[] = stdout.split("\n").filter((line) => line.startsWith("ok "));

if (rows.length !== expected.length || rows.some((row, index) => row !== expected[index])) {
  console.error(`expected:\n${expected.join("\n")}\nactual:\n${rows.join("\n")}\n${stderr}`);
  process.exit(1);
}

console.log(rows.join("\n"));
