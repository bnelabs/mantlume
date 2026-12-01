# Agent integration

Mantlume provides a local MCP server over stdio. The server reads newline-delimited JSON-RPC on stdin and writes protocol messages to stdout. It uses bundled data, with no calls to remote services. Download or build the app first and use the absolute path to its executable. In the packaged app the executable is `Mantlume.app/Contents/MacOS/mantlume`.

## Tools

| Tool | Result |
| --- | --- |
| `list_sources` | Machine-readable source links and bundle scope |
| `list_atlas_packs` | Records and provenance for registered offline source packs |
| `inspect_atlas_packs` | Exact source polygon records and available grid or nearby-feature results at a coordinate |
| `find_places` | Up to 50 matching names, coordinates, feature types and source records for a body |
| `lookup_earth_lithology` | A dominant GLiM rock class from the Earth grid |
| `lookup_map_unit` | Earth lithology or a lunar/Martian unit code and description at a supplied coordinate |
| `reference_case` | The default synthetic water inputs and rate settings |
| `simulate_calcite` | A deterministic 81-frame run with model ID, inputs, dissolved species and residual |
| `inspect_calcite` | Cell vectors in ångströms and fractional and Cartesian atom coordinates |

The server responds to MCP initialization, notifications and tool calls. Current releases negotiate protocol versions 2025-03-26, 2025-06-18 and 2025-11-25 for the implemented subset. [MCP stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

The pack tools use the same saved configuration as the app, or the paths explicitly provided in `MANTLUME_ATLAS_PACKS`. Restart the server after changing those paths. [Offline Atlas Packs](Atlas-Packs.md)

## Codex and Claude Code

From a terminal, substitute your actual executable path. These commands register a local server in the client’s configuration.

```sh
codex mcp add mantlume -- /absolute/path/to/mantlume mcp
claude mcp add --transport stdio mantlume -- /absolute/path/to/mantlume mcp
```

Check the client help and the official reference for configuration scopes and restart behavior. [Codex MCP](https://learn.chatgpt.com/docs/extend/mcp?surface=cli) · [Claude Code MCP](https://code.claude.com/docs/en/mcp)

## OpenCode

Add a local entry under the `mcp` key in OpenCode's configuration.

```json
{
  "mcp": {
    "mantlume": {
      "type": "local",
      "command": ["/absolute/path/to/mantlume", "mcp"],
      "enabled": true
    }
  }
}
```

[OpenCode MCP settings](https://opencode.ai/docs/mcp-servers/)

## Antigravity and other harnesses

An Antigravity client with stdio MCP support can start the same process using its MCP configuration. The generic MCP client entry supplies the executable as `command` and `["mcp"]` as `args`. A `dsh` client can use the same interface if it supports local stdio MCP. This alpha verifies the protocol round trip directly. Individual client versions and dsh integration remain to be verified. [Antigravity MCP](https://antigravity.google/docs/mcp)

For scripts and harnesses without MCP, run `mantlume sources`, `mantlume samples FILE.csv` or `mantlume simulate --input INPUT.json --output RESULT.json`. The CLI is also the path for saving project files from an automation step. [Output reference](Exports.md)
