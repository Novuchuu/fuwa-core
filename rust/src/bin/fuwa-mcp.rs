//! stdio MCP server. An AI app the person configured (Claude Desktop, and others) launches this.
//! It reads the same local settings as the desktop app. While those settings are off, it lists no tools.

fn main() {
    std::process::exit(fuwa_core::mcp::serve_stdio());
}
