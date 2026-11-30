const f = "deferral.rs";
let t = await Bun.file(f).text();
const start = t.indexOf("        |events| {\n            let reads = world_reads(events);\n            (reads > 26)\n");
if (start < 0) throw new Error("start");
t = t.slice(0, start) + `        |events| {
            let reads = world_reads(events);
            let final_messages = ["41", "42"]
                .iter()
                .filter(|id| deleted_message(events, id))
                .count();
            (reads > 26 && final_messages < 2)
                .then(|| format!("{reads} reads and {final_messages} of 2 messages went final"))
        },
    );
    assert!(world.gh("acquire").is_empty());
    let mut seen = admissions(&world);
    seen.sort();
    let mut expected = deferred_then_blocked(24, 2);
    expected.sort();
    assert_eq!(seen, expected);
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn a_persistent_outage_never_makes_a_message_final() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test = "deferral::a_persistent_outage_never_makes_a_message_final";
    let mut world = World::new("T2i", 1, true)?;
    world.script_refusals(
        &json!({"run.get": {"after_session": true, "replies": vec![json!({"status": 503}); 80]}}),
    )?;
    world.queue_message(91, &[push_offer(1, 9001, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event_unless(
        "fourteen deliveries of message 91",
        180,
        |_| admissions(&world).len() >= 14,
        |events| {
            deleted_message(events, "91")
                .then(|| "message 91 went final although GitHub was only unavailable".to_owned())
        },
    );
    assert!(!deleted_messages(&world).contains(&"91".to_owned()));
    assert!(acquire_ids(&world).is_empty());
    assert!(
        admissions(&world)
            .iter()
            .all(|line| line == DEFERRED_UNAVAILABLE),
        "{:?}",
        admissions(&world)
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    Ok(())
}
`;
await Bun.write(f, t);
