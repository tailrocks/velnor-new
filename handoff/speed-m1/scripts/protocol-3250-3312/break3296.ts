const file = process.argv[2]!;
const text = await Bun.file(file).text();
const next = text.replace("        if self.stopping {\n            return;\n        }\n        let Some(live) = self.connections.get_mut(connection)", "        let Some(live) = self.connections.get_mut(connection)");
if (next === text) throw new Error("no change");
await Bun.write(file, next);
