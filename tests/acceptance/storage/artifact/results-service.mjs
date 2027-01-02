// A stand-in for the GitHub service that gives the artifact client its signed addresses. It keeps one
// artifact and answers only the four calls that the client makes to upload and download it.
import assert from "node:assert";
import { startService } from "./actions.mjs";

const RUN = "run";
const JOB = "job";
export const ARTIFACT_ID = 1;

// Starts the service and points the client at it. `address(permissions)` makes the signed address of
// the artifact's blob.
export async function startResultsService(address) {
  let artifact;
  const answers = {
    CreateArtifact: async ({ name }) => {
      artifact = { name };
      return { ok: true, signed_upload_url: await address("cw") };
    },
    FinalizeArtifact: async ({ name, size, hash }) => {
      assert.strictEqual(name, artifact.name);
      Object.assign(artifact, { size, hash });
      return { ok: true, artifact_id: String(ARTIFACT_ID) };
    },
    ListArtifacts: async () => ({
      artifacts: [{
        workflow_run_backend_id: RUN, workflow_job_run_backend_id: JOB, database_id: String(ARTIFACT_ID),
        name: artifact.name, size: artifact.size,
      }],
    }),
    GetSignedArtifactURL: async ({ name }) => {
      assert.strictEqual(name, artifact.name);
      return { signed_url: await address("r") };
    },
  };
  // The client reads the run and the job from its token, and doesn't check the token's signature.
  const part = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const token = `${part({ alg: "none" })}.${part({ scp: `Actions.Results:${RUN}:${JOB}` })}.unsigned`;
  return { ...await startService("ArtifactService", answers, token), artifact: () => artifact };
}
