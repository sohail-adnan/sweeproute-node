// SweepRoute agent relay: GitHub runner -> queue -> Muse VM poller -> OpenRouter.
// No provider key here. Runner token and VM token are Worker secrets.
export class Relay {
  constructor(state, env) { this.state = state; this.env = env; }
  async fetch(req) {
    const url = new URL(req.url);
    const auth = req.headers.get("Authorization") || "";
    const isRunner = auth === `Bearer ${this.env.RUNNER_TOKEN}`;
    const isVM = auth === `Bearer ${this.env.VM_TOKEN}`;
    const json = (code, obj) => new Response(JSON.stringify(obj),
      { status: code, headers: { "Content-Type": "application/json" } });
    if (req.method === "POST" && url.pathname === "/jobs") {
      if (!isRunner) return json(401, { error: "bad token" });
      const body = await req.json();
      const payload = body.payload || {};
      if (payload.model !== "deepseek/deepseek-v4.1-flash-1214")
        return json(400, { error: "model not allowlisted" });
      const id = crypto.randomUUID();
      await this.state.storage.put(`job:${id}`,
        { id, status: "pending", payload, created: Date.now() });
      return json(200, { id });
    }
    if (req.method === "GET" && url.pathname.startsWith("/jobs/")) {
      if (!isRunner) return json(401, { error: "bad token" });
      const job = await this.state.storage.get(`job:${url.pathname.slice(6)}`);
      if (!job) return json(404, { error: "not found" });
      if (job.status === "done") {
        const out = { status: "done", result: job.result };
        await this.state.storage.delete(`job:${job.id}`);
        return json(200, out);
      }
      return json(200, { status: job.status, error: job.error || null });
    }
    if (req.method === "POST" && url.pathname === "/claim") {
      if (!isVM) return json(401, { error: "bad token" });
      const all = await this.state.storage.list({ prefix: "job:" });
      const claimed = [];
      for (const [key, job] of all) {
        if (claimed.length >= 16) break;
        if (job.status === "pending") {
          job.status = "running"; job.claimed = Date.now();
          await this.state.storage.put(key, job);
          claimed.push({ id: job.id, payload: job.payload });
        } else if (job.status === "running" && Date.now() - (job.claimed || 0) > 600000) {
          await this.state.storage.delete(key); // stale, drop
        }
      }
      return json(200, { jobs: claimed });
    }
    if (req.method === "POST" && url.pathname === "/complete") {
      if (!isVM) return json(401, { error: "bad token" });
      const body = await req.json();
      const job = await this.state.storage.get(`job:${body.id}`);
      if (!job) return json(404, { error: "not found" });
      job.status = body.error ? "error" : "done";
      job.result = body.result || null;
      job.error = body.error || null;
      delete job.payload;
      await this.state.storage.put(`job:${body.id}`, job);
      return json(200, { ok: true });
    }
    return json(404, { error: "not found" });
  }
}
export default {
  async fetch(req, env) {
    const id = env.RELAY.idFromName("sweeproute-agent-relay");
    return env.RELAY.get(id).fetch(req);
  }
};
