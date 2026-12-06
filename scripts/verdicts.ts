#!/usr/bin/env bun
// Review and label the filter's verdict_log (proposal-validation H1, H2, H9).
//
//   bun scripts/verdicts.ts report [hours]          unlabelled rows from the last N hours (default 24)
//   bun scripts/verdicts.ts label wanted|unwanted <id>...
//   bun scripts/verdicts.ts stats [shadow|enforce]  H1 pass rate and the H2 confusion table
//
// Reads the remote edge-mail-rep D1 through wrangler. Prints subjects and addresses to
// this terminal only; nothing is written to the repo.

const CONFIG = new URL("../crates/filter/wrangler.toml", import.meta.url).pathname;

type Row = Record<string, string | number | null>;

async function sql(command: string): Promise<Row[]> {
  const p = Bun.spawn(
    ["bunx", "wrangler", "d1", "execute", "edge-mail-rep", "--remote", "--json", "-c", CONFIG, "--command", command],
    { stdout: "pipe", stderr: "pipe" },
  );
  const out = await new Response(p.stdout).text();
  if ((await p.exited) !== 0) {
    throw new Error(`wrangler failed: ${out}${await new Response(p.stderr).text()}`);
  }
  return JSON.parse(out)[0].results;
}

const time = (s: number) =>
  new Date(s * 1000).toLocaleString("en-AU", { dateStyle: "short", timeStyle: "short" });
const cut = (s: unknown, n: number) => {
  const t = String(s ?? "");
  return t.length > n ? `${t.slice(0, n - 1)}…` : t;
};
const kind = (verdict: string) => verdict.split(";")[0];

async function report(hours: number) {
  const since = Math.floor(Date.now() / 1000) - hours * 3600;
  const rows = await sql(
    `SELECT id, created_at, mode, sender, header_from, subject, verdict, score, spf, dkim, dmarc
     FROM verdict_log WHERE label IS NULL AND created_at >= ${since} ORDER BY id`,
  );
  if (!rows.length) return console.log(`Nothing unlabelled in the last ${hours} h.`);
  for (const r of rows) {
    const score = r.score == null ? "  -  " : Number(r.score).toFixed(1).padStart(5);
    console.log(
      `${String(r.id).padStart(5)}  ${time(Number(r.created_at))}  ${score}  ${cut(r.verdict, 28).padEnd(28)}  ` +
        `${cut(r.header_from ?? r.sender, 34).padEnd(34)}  ${cut(r.subject, 50)}` +
        `  [spf=${r.spf ?? "-"} dkim=${r.dkim ?? "-"} dmarc=${r.dmarc ?? "-"}]`,
    );
  }
  console.log(`\n${rows.length} unlabelled. Label with: bun scripts/verdicts.ts label wanted|unwanted <id>...`);
}

async function label(which: string, ids: string[]) {
  if (which !== "wanted" && which !== "unwanted") throw new Error("label must be wanted or unwanted");
  if (!ids.length || !ids.every((i) => /^\d+$/.test(i))) throw new Error("ids must be numbers");
  const r = await sql(
    `UPDATE verdict_log SET label = '${which}', labelled_at = unixepoch() WHERE id IN (${ids.join(",")})
     RETURNING id`,
  );
  console.log(`Labelled ${r.length} as ${which}.`);
}

async function stats(mode: string) {
  if (mode !== "shadow" && mode !== "enforce") throw new Error("mode must be shadow or enforce");
  const rows = await sql(
    `SELECT id, created_at, label, verdict, score, header_from, sender, subject
     FROM verdict_log WHERE mode = '${mode}'`,
  );
  const labelled = rows.filter((r) => r.label);
  const kinds = ["deliver", "challenge", "reject", "defer"];
  const table: Record<string, Record<string, number>> = { wanted: {}, unwanted: {} };
  for (const r of labelled) {
    const k = kind(String(r.verdict));
    table[String(r.label)][k] = (table[String(r.label)][k] ?? 0) + 1;
  }
  console.log(`${mode}: ${rows.length} messages, ${labelled.length} labelled\n`);
  console.log(`            ${kinds.map((k) => k.padStart(10)).join("")}`);
  for (const l of ["wanted", "unwanted"]) {
    console.log(`${l.padEnd(12)}${kinds.map((k) => String(table[l][k] ?? 0).padStart(10)).join("")}`);
  }

  const wanted = labelled.filter((r) => r.label === "wanted");
  const free = wanted.filter((r) => kind(String(r.verdict)) === "deliver").length;
  if (wanted.length) {
    const pct = (100 * free) / wanted.length;
    console.log(`\nH1: ${free}/${wanted.length} wanted delivered free (${pct.toFixed(1)}%; pass mark 95%)`);
  }
  const unwanted = labelled.filter((r) => r.label === "unwanted");
  if (unwanted.length) {
    const stopped = unwanted.filter((r) => kind(String(r.verdict)) !== "deliver").length;
    console.log(`H2: ${stopped}/${unwanted.length} unwanted challenged, rejected or deferred`);
  }
  const missed = wanted.filter((r) => kind(String(r.verdict)) !== "deliver");
  if (missed.length) {
    console.log("\nWanted but not delivered free (each needs an explanation):");
    for (const r of missed) {
      console.log(`  ${r.id}  ${time(Number(r.created_at))}  ${r.verdict}  ${r.header_from ?? r.sender}  ${cut(r.subject, 50)}`);
    }
  }
}

const [cmd, ...args] = Bun.argv.slice(2);
try {
  if (cmd === "report") await report(Number(args[0] ?? 24));
  else if (cmd === "label") await label(args[0], args.slice(1));
  else if (cmd === "stats") await stats(args[0] ?? "shadow");
  else console.log("usage: bun scripts/verdicts.ts report [hours] | label wanted|unwanted <id>... | stats [shadow|enforce]");
} catch (e) {
  console.error(String(e instanceof Error ? e.message : e));
  process.exit(1);
}
