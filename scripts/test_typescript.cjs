const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { spawnSync } = require('node:child_process');

const repo = path.resolve(__dirname, '..');
const scratchRoot = fs.realpathSync(os.tmpdir());
const output = fs.mkdtempSync(path.join(scratchRoot, 'docdex-typescript-'));
let shared, identity, middleware, errors, workspace, gate;

test.before(() => {
  const compiler = path.join(repo, 'node_modules/typescript/bin/tsc');
  const result = spawnSync(process.execPath, [compiler, '--project', path.join(repo, 'tsconfig.json'),
    '--noEmit', 'false', '--outDir', output], { cwd: repo, encoding: 'utf8' });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  shared = require(path.join(output, 'shared/errors.js'));
  identity = require(path.join(output, 'core/repo.js'));
  middleware = require(path.join(output, 'mcp/middleware.js'));
  errors = require(path.join(output, 'mcp/errors.js'));
  workspace = require(path.join(output, 'core/workspace.js')).getWorkspaceStore();
  gate = require(path.join(output, 'mcp/tools/handler.js'));
});

test.after(() => {
  // Delete only the unique directory owned by this test, under the resolved temp root.
  assert.equal(path.dirname(path.resolve(output)), scratchRoot);
  assert.ok(path.basename(output).startsWith('docdex-typescript-'));
  fs.rmSync(output, { recursive: true, force: true });
});

test('error envelopes preserve code, message and optional details', () => {
  const details = { repoId: 'owner/repo' };
  assert.deepEqual(shared.createErrorEnvelope(shared.ErrorCode.UNKNOWN_REPO, 'Unknown repo', details), {
    success: false,
    error: { code: shared.ErrorCode.UNKNOWN_REPO, message: 'Unknown repo', details },
  });
  const bare = shared.createErrorEnvelope(shared.ErrorCode.INTERNAL_ERROR, 'Failed');
  assert.equal(bare.success, false);
  assert.equal(bare.error.code, shared.ErrorCode.INTERNAL_ERROR);
  assert.equal(bare.error.message, 'Failed');
  assert.equal(bare.error.details, undefined);
});

test('repo identity normalizes supported forms and preserves store freshness', async () => {
  for (const value of ['Owner/Repo', 'https://github.com/Owner/Repo.git', 'git@github.com:Owner/Repo.git']) {
    assert.equal(identity.normalizeRepoIdentifier(value), 'owner/repo');
  }
  assert.equal(identity.normalizeRepoIdentifier('invalid'), null);
  assert.deepEqual(await identity.resolveRepoIdentity('owner/repo', { get: async () => null }), {
    id: 'owner/repo', fingerprint: null, isIndexed: false, isStale: false,
  });
  for (const isStale of [true, false]) {
    const record = { fingerprint: 'fingerprint', indexedAt: 123, isStale };
    assert.deepEqual(await identity.resolveRepoIdentity('owner/repo', { get: async () => record }), {
      id: 'owner/repo', fingerprint: 'fingerprint', isIndexed: true, isStale,
    });
  }
});

test('middleware rejects missing, invalid, unknown and stale repos before handler execution', async () => {
  let calls = 0;
  const handler = async () => { calls++; return 'ok'; };
  const unknown = middleware.withRepoHandling(handler, { repoStore: { get: async () => null } });
  assert.equal((await unknown({})).error.code, shared.ErrorCode.MISSING_REPO);
  assert.equal((await unknown({ repo: 'invalid' })).error.code, shared.ErrorCode.INVALID_REPO_FORMAT);
  assert.equal((await unknown({ repo: 'owner/repo' })).error.code, shared.ErrorCode.UNKNOWN_REPO);
  const stale = middleware.withRepoHandling(handler, { repoStore: {
    get: async () => ({ fingerprint: 'fp', indexedAt: 123, isStale: true }),
  } });
  assert.equal((await stale({ repo: 'owner/repo' })).error.code, shared.ErrorCode.STALE_INDEX);
  assert.equal(calls, 0);
});

test('middleware passes identity, enforces size, and maps unexpected failures', async (t) => {
  const context = { repoStore: { get: async () => ({ fingerprint: 'fp', indexedAt: 123 }) } };
  const wrapped = middleware.withRepoHandling(async (args, resolved) => ({ args, resolved }), context);
  const result = await wrapped({ repo: 'Owner/Repo' });
  assert.equal(result.resolved.id, 'owner/repo');
  assert.equal(result.resolved.fingerprint, 'fp');
  assert.equal(result.resolved.isStale, false);
  const large = middleware.withRepoHandling(async () => 'too large', { ...context, maxResultSize: 1 });
  assert.equal((await large({ repo: 'owner/repo' })).error.code, shared.ErrorCode.RESULT_SIZE_EXCEEDED);
  t.mock.method(console, 'error', () => {});
  const failure = middleware.withRepoHandling(async () => { throw new Error('private detail'); }, context);
  const response = await failure({ repo: 'owner/repo' });
  assert.equal(response.error.code, shared.ErrorCode.INTERNAL_ERROR);
  assert.equal(JSON.stringify(response).includes('private detail'), false);
});

test('MCP gate fails closed and passes validated context to a successful handler', async () => {
  let calls = 0;
  const wrapped = gate.withRepoGate(async (_args, context) => {
    calls++;
    assert.equal(context.repo.rootPath, '/workspace');
    assert.equal(context.requestId, 'request');
    return { content: [{ type: 'text', text: 'ok' }] };
  });
  const code = (result) => JSON.parse(result.content[0].text).code;
  assert.equal(code(await wrapped({}, {})), errors.McpErrorCode.MISSING_REPO);
  assert.equal(code(await wrapped({ repo: 'gate-unknown' }, {})), errors.McpErrorCode.UNKNOWN_REPO);
  workspace.register({ id: 'gate-stale', path: '/workspace', indexState: 'stale' });
  assert.equal(code(await wrapped({ repo: 'gate-stale' }, {})), errors.McpErrorCode.STALE_INDEX);
  assert.equal(calls, 0);
  workspace.register({ id: 'gate-ready', path: '/workspace', indexState: 'ready' });
  assert.deepEqual(await wrapped({ repo: 'gate-ready' }, { requestId: 'request' }), {
    content: [{ type: 'text', text: 'ok' }],
  });
  assert.equal(calls, 1);
});

test('MCP gate maps oversized output, known errors and unexpected exceptions', async () => {
  workspace.register({ id: 'gate-errors', path: '/workspace', indexState: 'ready' });
  const args = { repo: 'gate-errors' };
  const run = async (handler) => {
    const response = await gate.withRepoGate(handler)(args, {});
    assert.equal(response.isError, true);
    return JSON.parse(response.content[0].text);
  };
  const large = await run(async () => ({ content: [{ type: 'text', text: 'x'.repeat(1024 * 1024) }] }));
  assert.equal(large.code, errors.McpErrorCode.MAX_SIZE_EXCEEDED);
  const known = await run(async () => {
    throw new errors.McpError(errors.McpErrorCode.RATE_LIMIT, 'Try later', { retryable: true });
  });
  assert.equal(known.code, errors.McpErrorCode.RATE_LIMIT);
  assert.equal(known.message, 'Try later');
  assert.deepEqual(known.details, { retryable: true });
  const unexpected = await run(async () => { throw new Error('private detail'); });
  assert.equal(unexpected.code, errors.McpErrorCode.INTERNAL_ERROR);
  assert.equal(JSON.stringify(unexpected).includes('private detail'), false);
});
