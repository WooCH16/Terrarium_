// agy 워커의 ask_operator(MCP, stdio, 의존성 없음). 묻고 기다리는 통로는 Pi 확장(pi-ask.js)의 것을 그대로 쓴다.
// 설정에는 timeoutSeconds: -1을 둔다(기본 3분이면 답을 기다리지 못한다, T8 2차).
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { createAsker, toolText, ASK_DESCRIPTION, ASK_PARAMETERS } from './pi-ask.js';

// JSON-RPC 메시지 하나의 응답. 알림(id 없음)은 null.
export async function handle(message, asker) {
  const { id, method, params } = message ?? {};
  if (id === undefined) return null;
  const ok = (result) => ({ jsonrpc: '2.0', id, result });
  const no = (code, text) => ({ jsonrpc: '2.0', id, error: { code, message: text } });
  if (method === 'initialize') return ok({ protocolVersion: params?.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: 'terrarium', version: '1' } });
  if (method === 'ping') return ok({});
  if (method === 'tools/list') return ok({ tools: [{ name: 'ask_operator', description: ASK_DESCRIPTION, inputSchema: ASK_PARAMETERS }] });
  if (method === 'tools/call') {
    if (params?.name !== 'ask_operator') return no(-32602, 'unknown tool');
    let r;
    try { r = await asker.ask('질문', params.arguments?.question ?? ''); } catch { r = { none: true }; }
    return ok({ content: [{ type: 'text', text: toolText(r, asker.limit) }] });
  }
  return no(-32601, 'method not found');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { runNative } = await import('../native.mjs');
  const native = runNative('agy-mcp', process.argv.slice(2));
  if (native !== null) process.exit(native);
  const asker = createAsker(process.env);
  createInterface({ input: process.stdin }).on('line', async (line) => {
    let message;
    try { message = JSON.parse(line); } catch { return; }
    const response = await handle(message, asker);
    if (response) process.stdout.write(`${JSON.stringify(response)}\n`);
  }).on('close', () => process.exit(0));
}
