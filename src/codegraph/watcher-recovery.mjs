// The bundled Node launcher prepends the unified diff as watcherPatch.
// Only this process and its native daemon (which inherits execArgv) use it.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire, registerHooks } from 'node:module';
import { pathToFileURL } from 'node:url';
import { isMainThread } from 'node:worker_threads';

if (isMainThread) {
    const require = createRequire(process.argv[1]);
    const file = require.resolve('../sync/watcher.js');
    const target = pathToFileURL(file).href;
    const original = readFileSync(file, 'utf8').replaceAll('\r\n', '\n');
    // JanYork/codegraph v1.5.0-lwc.1, commit 0740ef0f4621. Pin the
    // executable JS, not the sourcemap or the TypeScript development tree.
    if (createHash('sha256').update(original).digest('hex') !==
        'c6ed11afb1aeab5079d6c285f707502f461570d67786ef9a99625c2f1f9afeba') {
        throw new Error('Unexpected bundled CodeGraph watcher for v1.5.0-lwc.1');
    }

    const lines = original.split('\n');
    // Apply bottom-up so each hunk uses the original line numbers.
    for (const hunk of watcherPatch.replaceAll('\r\n', '\n').split('\n@@ ').slice(1).reverse()) {
        const [header, ...body] = hunk.split('\n');
        const [, start, count] = header.match(/^-(\d+),(\d+) /);
        const replacement = body.filter(line => /^[ +]/.test(line)).map(line => line.slice(1));
        lines.splice(Number(start) - 1, Number(count), ...replacement);
    }
    const source = lines.join('\n');
    if (createHash('sha256').update(source).digest('hex') !==
        'b6e0e8bb614479c82e6e04706293749dd1a1b0d51b926086efa84d25c774602a') {
        throw new Error('Bundled CodeGraph watcher recovery patch mismatch');
    }
    const extraction = pathToFileURL(require.resolve('../extraction/index.js')).href;
    registerHooks({
        load(url, context, nextLoad) {
            if (url === target) return { format: 'commonjs', source, shortCircuit: true };
            if (url === extraction) {
                // A delivered OS event carries stronger evidence than a stat
                // fingerprint. Same-length saves can share an mtime on HFS+.
                const original = readFileSync(new URL(url), 'utf8').replaceAll('\r\n', '\n');
                if (createHash('sha256').update(original).digest('hex') !==
                    '02abf9ef3a5a843decd7a37b3ed0a43fa61215cdca37c82b927ab3ecd71d0e48') {
                    throw new Error('Unexpected bundled CodeGraph extraction for v1.5.0-lwc.1');
                }
                const scoped = original.replace('if (stat.size === tracked.size &&',
                    'if (!scopedPaths && stat.size === tracked.size &&');
                return { format: 'commonjs', source: scoped, shortCircuit: true };
            }
            return nextLoad(url, context);
        }
    });

    // The native proxy serves in-process on a hello mismatch. An old daemon
    // can finish existing sessions without a new launcher inheriting its bug.
    const version = require('../mcp/version.js');
    version.CodeGraphPackageVersion += '+lwc.watch.2';
}
