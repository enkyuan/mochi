// The programs behind a comparison: clone a site, rebuild it, build the project, serve both.
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { createWriteStream, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { placeOf, type SitePage } from "./page";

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
        return addressFrom(server, / at (http:\/\/\S+)\s/, `mochi serve ${folder}`);
    }

    /**
     * Serve a built project. Its server says where it listens; whoever answers at the port that was
     * free a moment ago could be another program.
     */
    async serveProject(project: string): Promise<string> {
        if (!existsSync(join(project, ".output/server/index.mjs"))) throw new Error(`${project} is not built`);
        // With `TEST` set it would say nothing.
        const env = { PORT: String(freePort()), HOST: "127.0.0.1", TEST: "" };
        const server = this.start("serve-rebuilt", process.execPath, ["run", "start"], project, env);
        const address = await addressFrom(server, /Listening on: (http:\/\/\S+)\s/, project);
        return new URL(address).origin;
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

/** The address that a server says it listens at. */
function addressFrom(server: ChildProcess, pattern: RegExp, name: string): Promise<string> {
    return new Promise((done, failed) => {
        let said = "";
        const fail = (why: string) => failed(new Error(`${name} ${why}:\n${said}`));
        const late = setTimeout(() => fail("did not say where it listens"), 30_000);
        const hear = (text: Buffer) => {
            said += text;
            const address = said.match(pattern);
            if (!address) return;
            clearTimeout(late);
            done(address[1]);
        };
        server.stdout!.on("data", hear);
        server.stderr!.on("data", hear);
        server.on("exit", () => {
            clearTimeout(late);
            fail("stopped");
        });
        server.on("error", failed);
    });
}

function freePort() {
    const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response() });
    const port = server.port;
    server.stop(true);
    return port!;
}

/** What a project says about itself. */
interface ProjectReport {
    /** The capture it was made from. */
    capture: string;
    routes: { plan: { path: string; url: string } }[];
    skipped_routes: { url: string; reason: string }[];
}
export function projectReport(project: string): ProjectReport {
    return JSON.parse(readFileSync(join(project, ".mochi/semantic/project.report.json"), "utf8"));
}

export interface MissingPage {
    address: string;
    reason: string;
}
/** The captured pages that a project has no route for. With another query it is another page. */
export function missingPages({ routes, skipped_routes }: ProjectReport, pages: SitePage[]): MissingPage[] {
    const id = (url: URL) => url.origin + placeOf(url);
    const there = new Set(routes.map(({ plan }) => id(new URL(plan.url))));
    const reasons = new Map(skipped_routes.map(({ url, reason }) => [id(new URL(url)), reason]));
    return pages
        .filter(({ address }) => !there.has(id(address)))
        .map(({ address }) => ({ address: address.href, reason: reasons.get(id(address)) ?? "not said" }));
}
