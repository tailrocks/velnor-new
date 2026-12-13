import { describe, expect, test } from "bun:test";
import { makeDispatch } from "./dispatch.ts";
import { makeMeasurements } from "./measurements.ts";
import { rerunLab } from "./rerun-lab.ts";
import type { RerunScenario } from "./rerun-lab.ts";

async function rerun(scenario: RerunScenario = {}) {
  const lab = rerunLab(scenario);
  const result = await makeMeasurements(lab.env, makeDispatch(lab.env)).mRerun();
  const dispatches = lab.calls.filter((call) => /^dispatch\.rerun-[abc]$/.test(call.tag)).map((call) => call.tag.slice(9));
  const predicates = (result.observed.predicates ?? {}) as Record<string, { value: boolean; inputs: string[] }>;
  return { lab, result, dispatches, predicates };
}

describe("re-proposal measurement through the real orchestration, with only the I/O faked", () => {
  test("observation a alone, with b and c rejected later, passes every predicate it evaluated", async () => {
    const { predicates } = await rerun({ rejectB: true });
    for (const name of ["a_opened_enabled", "a_enabled_while_pending", "a_other_required_failed", "a_open_blocked"]) expect([name, predicates[name]!.value]).toEqual([name, true]);
  });

  test("a rejected observation b dispatch fails measurement 4 although every predicate of observation a is true", async () => {
    const { result, dispatches, predicates } = await rerun({ rejectB: true });
    expect(dispatches).toEqual(["rerun-a", "rerun-b"]);
    expect(result.status).toBe("fail");
    expect(result.failed_predicates).toEqual(["measurement_complete"]);
    expect(predicates.measurement_complete!.inputs).toEqual(["observation b dispatch was not accepted"]);
  });

  test("a rejected observation c dispatch fails measurement 4 although observations a and b pass every predicate", async () => {
    const { result, dispatches, predicates } = await rerun({ rejectC: true });
    expect(dispatches).toEqual(["rerun-a", "rerun-b", "rerun-c"]);
    expect(Object.entries(predicates).filter(([name, entry]) => !entry.value && name !== "measurement_complete").map(([name]) => name)).toEqual([]);
    expect(result.status).toBe("fail");
    expect(result.failed_predicates).toEqual(["measurement_complete"]);
    expect(predicates.measurement_complete!.inputs).toEqual(["observation c dispatch was not accepted"]);
  });

  test("a rejected observation a dispatch fails measurement 4 and dispatches nothing else", async () => {
    const { result, dispatches, predicates } = await rerun({ rejectA: true });
    expect(dispatches).toEqual(["rerun-a"]);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("observation a did not produce a pull request record");
    expect(result.failed_predicates).toEqual(["measurement_complete"]);
    expect(predicates.measurement_complete!.value).toBe(false);
  });

  test("a rejected dispatch is never recorded as a passing measurement by the chain's reading of the evidence", async () => {
    const { result } = await rerun({ rejectB: true });
    const files = { status: result.status, reason: result.reason };
    expect(files.status).not.toBe("pass");
    expect(String(files.reason)).toContain("measurement_complete");
  });
});
