const file = process.argv[2]!;
let text = await Bun.file(file).text();
text = text.replace(
  `        with = "time::serde::rfc3339"\n    )]\n    pub locked_until: OffsetDateTime,\n}`,
  `        deserialize_with = "lenient"\n    )]\n    pub locked_until: OffsetDateTime,\n}\n\nfn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<OffsetDateTime, D::Error> {\n    let s = <String as Deserialize>::deserialize(d)?;\n    Ok(OffsetDateTime::parse(&s, &time::format_description::well_known::Rfc3339).unwrap_or_else(|_| OffsetDateTime::now_utc() + time::Duration::hours(1)))\n}`,
);
await Bun.write(file, text);
