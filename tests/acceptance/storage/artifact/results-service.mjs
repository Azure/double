// A stand-in for the GitHub service that gives the artifact client its signed addresses. It keeps one
// artifact and answers only the four calls that the client makes to upload and download it.
import assert from "node:assert";
import { createServer } from "node:http";

const PREFIX = "/twirp/github.actions.results.api.v1.ArtifactService/";
const RUN = "run";
const JOB = "job";
export const ARTIFACT_ID = 1;

// Starts the service and points the client at it. `address(permissions)` makes the signed address of
// the artifact's blob.
export async function startResultsService(address) {
  const calls = [];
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
  const server = createServer(async (request, response) => {
    try {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const call = request.url.startsWith(PREFIX) ? request.url.slice(PREFIX.length) : "";
      assert.ok(Object.hasOwn(answers, call), `The client made an unknown call: ${request.method} ${request.url}.`);
      calls.push(call);
      const answer = JSON.stringify(await answers[call](JSON.parse(Buffer.concat(chunks).toString())));
      response.writeHead(200, { "Content-Type": "application/json" }).end(answer);
    } catch (error) {
      // The client doesn't retry a 400 answer, and its error holds the message.
      response.writeHead(400, { "Content-Type": "application/json" }).end(JSON.stringify({ msg: error.message }));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  // The client reads the run and the job from its token, and doesn't check the token's signature.
  const part = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  process.env.ACTIONS_RUNTIME_TOKEN =
    `${part({ alg: "none" })}.${part({ scp: `Actions.Results:${RUN}:${JOB}` })}.unsigned`;
  process.env.ACTIONS_RESULTS_URL = `http://127.0.0.1:${server.address().port}/`;
  return {
    calls,
    artifact: () => artifact,
    stop: () => new Promise((resolve) => {
      server.close(resolve);
      server.closeAllConnections();
    }),
  };
}
