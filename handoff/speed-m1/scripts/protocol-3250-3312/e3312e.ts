async function sub(f: string, old: string, add: string) {
  const t = await Bun.file(f).text();
  if (t.split(old).length - 1 !== 1) throw new Error(`${f}: ${old.slice(0, 50)}`);
  await Bun.write(f, t.replace(old, add));
}
await sub("rust_runner_controller_public.rs", `mod deadline;\n`, `mod deadline;\n#[path = "rust_runner_controller_public/deferral.rs"]\nmod deferral;\n`);
const d = "rust_runner_controller_public/deferral.rs";
await sub(d, `    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    Ok(())
}
`, `    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
`);
