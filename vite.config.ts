import { defineConfig, type Plugin, type ViteDevServer } from 'vite';
import { spawn } from 'node:child_process';
import { copyFileSync, createReadStream, existsSync, mkdirSync, renameSync, statSync } from 'node:fs';
import { resolve } from 'node:path';

/** Serves the untouched game image from ./game in dev *and* preview (it is never copied into dist). */
function gameFiles(): Plugin {
  const handler = (req: any, res: any, next: any) => {
    const url = decodeURIComponent((req.url ?? '').split('?')[0]);
    if (!url.startsWith('/game/')) return next();
    const file = resolve(__dirname, '.' + url);
    if (!file.startsWith(resolve(__dirname, 'game')) || !existsSync(file) || !statSync(file).isFile()) {
      res.statusCode = 404;
      return res.end('not found');
    }
    res.setHeader('Content-Type', 'application/octet-stream');
    res.setHeader('Content-Length', String(statSync(file).size));
    createReadStream(file).pipe(res);
  };
  return {
    name: 'ecstatica-game-files',
    configureServer(server) { server.middlewares.use(handler); },
    configurePreviewServer(server) { server.middlewares.use(handler); },
  };
}

const WASM_SRC = resolve(__dirname, 'target/wasm32-unknown-unknown/release/ecstatica_web.wasm');
const WASM_OUT = resolve(__dirname, 'public/ecstatica.wasm');

/** `cargo build -p ecstatica-web` → public/ecstatica.wasm (same as `npm run build:wasm`). Never throws. */
function cargoBuild(log: (msg: string) => void): Promise<boolean> {
  return new Promise(done => {
    const t0 = Date.now();
    let stderr = '';
    const p = spawn('cargo', ['build', '-p', 'ecstatica-web', '--target', 'wasm32-unknown-unknown', '--release', '--color', 'never'],
      { cwd: __dirname, stdio: ['ignore', 'ignore', 'pipe'] });
    p.stderr.on('data', d => { stderr += d; });
    p.on('error', err => { log(`cargo unavailable (${err.message}); play.html needs public/ecstatica.wasm`); done(false); });
    p.on('close', code => {
      if (code !== 0) { log(`cargo build failed:\n${stderr.trim().split('\n').slice(-25).join('\n')}`); return done(false); }
      try {
        mkdirSync(resolve(__dirname, 'public'), { recursive: true });
        copyFileSync(WASM_SRC, WASM_OUT + '.tmp');
        renameSync(WASM_OUT + '.tmp', WASM_OUT); // atomic: a request never sees a half-written module
        log(`ecstatica.wasm rebuilt in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
        done(true);
      } catch (err) { log(`copying wasm failed: ${(err as Error).message}`); done(false); }
    });
  });
}

/** Builds the Rust engine for the browser: once at startup, again whenever crates/ changes (dev reloads play.html). */
function engineWasm(): Plugin {
  let server: ViteDevServer | undefined;
  let isBuild = false;
  let running = false, again = false, timer: ReturnType<typeof setTimeout> | undefined;
  const log = (m: string) => (server?.config.logger ?? console).info(`\x1b[33m[wasm]\x1b[0m ${m}`, { timestamp: true } as any);
  const rebuild = async () => {
    if (running) { again = true; return; }
    running = true;
    const ok = await cargoBuild(log);
    running = false;
    if (ok) server?.ws.send({ type: 'full-reload', path: '/play.html' });
    if (again) { again = false; void rebuild(); }
  };
  return {
    name: 'ecstatica-engine-wasm',
    configResolved(c) { isBuild = c.command === 'build'; },
    configureServer(s) {
      server = s;
      void rebuild();
      const crates = resolve(__dirname, 'crates');
      s.watcher.add(crates);
      const onFs = (file: string) => {
        if (!file.startsWith(crates) || !/\.(rs|toml)$/.test(file)) return;
        clearTimeout(timer); timer = setTimeout(rebuild, 250);
      };
      s.watcher.on('change', onFs); s.watcher.on('add', onFs); s.watcher.on('unlink', onFs);
    },
    async buildStart() {
      if (!isBuild) return;
      if (!(await cargoBuild(m => this.info(m))) && !existsSync(WASM_OUT))
        this.warn('public/ecstatica.wasm is missing — play.html will not be able to start the engine');
    },
  };
}

export default defineConfig({
  base: './', // relative URLs, so the build works under any path (GitHub Pages serves /re-estatica/)
  plugins: [gameFiles(), engineWasm()],
  build: {
    target: 'es2022',
    rollupOptions: {
      input: {
        index: resolve(__dirname, 'index.html'),
        viewer: resolve(__dirname, 'viewer.html'),
        play: resolve(__dirname, 'play.html'),
      },
    },
  },
});
