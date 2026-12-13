import { buildRealEnv } from "./real-env.ts";
import { makeTrial } from "./trial.ts";

await makeTrial(buildRealEnv()).main(process.argv.slice(2));
