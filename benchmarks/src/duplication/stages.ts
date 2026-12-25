// The programs behind a comparison: clone a site, rebuild it, build the project, serve both.
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { createWriteStream, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

export class Stages {
    private readonly servers: ChildProcess[] = [];
    constructor(
        readonly out: string,
        private readonly mochi: string,
    ) {
        mkdirSync(join(out, "logs"), { recursive: true });
    }

    /** Run one program to its end; its output goes to `logs/<name>.log`. */
    private run(name: string, command: string, args: string[], cwd = ".", env = {}) {
        const from = Date.now();
        const { status, stdout, stderr, error } = spawnSync(command, args, {
            cwd,
            env: { ...process.env, ...env },
            encoding: "utf8",
            maxBuffer: 1 << 28,
        });
        const said = `${stdout ?? ""}${stderr ?? ""}${error ?? ""}`;
        writeFileSync(join(this.out, "logs", `${name}.log`), said);
        if (status !== 0) throw new Error(`${name} failed:\n${said.trim().split("\n").slice(-25).join("\n")}`);
        console.log(`${name}: ${((Date.now() - from) / 1000).toFixed(1)} s`);
    }

    clone(url: string, pages: string, viewports: string) {
        const capture = join(this.out, "capture");
        const limits = ["--max-pages", pages, "--source-viewports", viewports];
        this.run("clone", this.mochi, ["clone", url, "--out", capture, "--source-evidence", ...limits]);
        return capture;
    }

    /**
     * Rebuild a capture twice: with the captured CSS, then with Tailwind classes, checked against
     * the Tailwind that the first project installed. Both projects must type-check.
     */
    rebuild(capture: string) {
        const project = (styles: string) => join(this.out, styles, "project");
        const assemble = (styles: string, options: string[], env = {}) =>
            this.run(
                `rebuild-${styles}`,
                this.mochi,
                ["semantic", capture, "--out", join(this.out, styles), "--assemble", ...options],
                ".",
                env,
            );
        assemble("captured-css", ["--captured-css"]);
        this.check(project("captured-css"), "captured-css");
        const tailwind = resolve(project("captured-css"), "node_modules/tailwindcss");
        assemble("tailwind", [], { MOCHI_TAILWIND_DIR: process.env.MOCHI_TAILWIND_DIR ?? tailwind });
        return project("tailwind");
    }

    check(project: string, name: string) {
        this.run(`install-${name}`, process.execPath, ["install", "--frozen-lockfile"], project);
        this.run(`type-check-${name}`, process.execPath, ["run", "check"], project);
    }

    build(project: string) {
        this.check(project, "tailwind");
        this.run("build", process.execPath, ["run", "build"], project);
    }

    /** Serve a capture or a folder of files; the address is what `mochi serve` says. */
    async serveFiles(folder: string): Promise<string> {
        const server = this.start("serve-original", this.mochi, ["serve", folder, "--port", String(freePort())]);
        return new Promise((done, failed) => {
            let said = "";
            const hear = (text: Buffer) => {
                said += text;
                const address = said.match(/ at (http:\/\/\S+)/);
                if (address) done(address[1]);
            };
            server.stdout.on("data", hear);
            server.stderr.on("data", hear);
            server.on("exit", () => failed(new Error(`mochi serve ${folder} stopped:\n${said}`)));
            server.on("error", failed);
        });
    }

    async serveProject(project: string): Promise<string> {
        const port = freePort();
        if (!existsSync(join(project, ".output/server/index.mjs"))) throw new Error(`${project} is not built`);
        const env = { PORT: String(port), HOST: "127.0.0.1" };
        this.start("serve-rebuilt", process.execPath, ["run", "start"], project, env);
        const address = `http://127.0.0.1:${port}`;
        for (const end = Date.now() + 30_000; Date.now() < end; await Bun.sleep(100))
            if (await fetch(address).then(() => true, () => false)) return address;
        throw new Error(`${project} did not answer on ${address}`);
    }

    private start(name: string, command: string, args: string[], cwd = ".", env = {}) {
        const server = spawn(command, args, { cwd, env: { ...process.env, ...env } });
        const log = createWriteStream(join(this.out, "logs", `${name}.log`), { flags: "a" });
        // A server whose output nobody reads stops once the pipe is full.
        server.stdout.pipe(log, { end: false });
        server.stderr.pipe(log, { end: false });
        this.servers.push(server);
        return server;
    }

    stop() {
        for (const server of this.servers) server.kill();
    }
}

function freePort() {
    const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response() });
    const port = server.port;
    server.stop(true);
    return port!;
}

/** The capture a project was made from, and its routes. */
export function projectReport(project: string): { capture: string; routes: string[] } {
    const file = join(project, ".mochi/semantic/project.report.json");
    const report = JSON.parse(readFileSync(file, "utf8"));
    return {
        capture: report.capture,
        routes: report.routes.map((route: { plan: { path: string } }) => route.plan.path),
    };
}
