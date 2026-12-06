/*
 * Snippets for the experimental local MCP server. The server itself is in rust/src/mcp.rs.
 * These strings stay on this computer: the address is always 127.0.0.1, and the token is the one
 * the app made for this install. Nothing here talks to a network.
 */

export interface McpToolInfo {
  app: string;
  name: string;
  label: string;
}

export interface McpAppStatus {
  id: string;
  name: string;
  enabled: boolean;
  tools: string[];
}

export interface McpStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  token: string;
  apps: McpAppStatus[];
  catalog: McpToolInfo[];
}

export interface McpPatch {
  enabled?: boolean;
  apps?: Record<string, { enabled: boolean; tools: string[] }>;
}

export interface McpLogEntry {
  at: number;
  tool: string;
  ok: boolean;
  note: string;
}

/** The only address the snippets ever name. */
export function localMcpUrl(port: number): string | null {
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  return `http://127.0.0.1:${port}/mcp`;
}

/** Cursor's mcp.json, HTTP on this computer, with the install's token. */
export function cursorConfig(port: number, token: string): string | null {
  const url = localMcpUrl(port);
  if (!url || !token) return null;
  return JSON.stringify({ mcpServers: { fuwa: { url, headers: { Authorization: `Bearer ${token}` } } } }, null, 2);
}

/** Claude Desktop, the same local HTTP server. */
export function claudeConfig(port: number, token: string): string | null {
  const url = localMcpUrl(port);
  if (!url || !token) return null;
  return JSON.stringify({ mcpServers: { fuwa: { type: 'http', url, headers: { Authorization: `Bearer ${token}` } } } }, null, 2);
}

/** Claude Desktop can also launch `fuwa-mcp` itself. That program reads the same on/off switch. */
export function claudeStdioConfig(): string {
  return JSON.stringify({ mcpServers: { fuwa: { command: 'fuwa-mcp' } } }, null, 2);
}
