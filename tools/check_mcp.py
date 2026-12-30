#!/usr/bin/env python3
"""Optional interoperability check. Run with an installed official mcp SDK (1.x or 2.x)."""
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile
from importlib.metadata import version

import mcp


async def exercise(client):
    tools = (await client.list_tools()).tools
    assert [tool.name for tool in tools] == ["okctx_context"]

    async def read(**args):
        result = await client.call_tool("okctx_context", args)
        assert len(result.content) == 1
        text = result.content[0].text
        assert len(text.encode()) <= 310
        assert "PRIVATE" not in text
        error = getattr(result, "is_error", getattr(result, "isError", False))
        return text if error else json.loads(text)

    doc = (await read(query="Release"))["rows"][0][0]
    assert doc == "project:ops/release.md"
    outline = await read(id=doc, cite=True)
    assert outline["rows"][1] == [2, 2, "Verify"]
    token = outline["revision"]
    hit = (await read(query="ERR_42", literal=True))["rows"][0]
    assert hit[:2] == [doc, 6]
    selected = await read(id=doc, line=hit[1], if_revision=token)
    assert selected["text"] == "ERR_42 배포 확인\n"
    assert selected["lines"] == [6, 6]
    parts = []
    offset = 0
    while True:
        chunk = await read(id=doc, section=2, offset=offset, if_revision=token)
        parts.append(chunk["text"])
        if "next" not in chunk:
            break
        assert chunk["next"] > offset
        offset = chunk["next"]
    assert len(parts) > 1
    assert "".join(parts) == body
    assert isinstance(await read(id="project:other.md"), str)
    source.write_text("# Revised\n", encoding="utf-8")
    assert "changed" in await read(id=doc, section=2, if_revision=token)
    print(f"mcp {version('mcp')} OK, {len(parts)} pages")


async def run():
    params = mcp.StdioServerParameters(
        command=str(Path(sys.argv[1]).resolve(strict=True)),
        args=["mcp", "--markdown", str(root / "docs"), "--under", "project:ops/",
              "--budget", "310"],
        env={**{k: v for k, v in os.environ.items() if k in {"PATH", "SYSTEMROOT", "HOME"}},
             **{"OKCTX_" + k: str(root / k.lower()) for k in
                ("CACHE", "PROJECT", "GLOBAL", "MODELS", "CONFIG")}},
    )
    if hasattr(mcp, "Client"):
        async with mcp.Client(params, mode="2026-07-28") as client:
            await exercise(client)
    else:
        async with mcp.stdio_client(params) as streams:
            async with mcp.ClientSession(*streams) as client:
                info = await client.initialize()
                assert info.serverInfo.name == "okctx"
                await exercise(client)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="okctx-mcp-") as directory:
        root = Path(directory)
        source = root / "docs/ops/release.md"
        source.parent.mkdir(parents=True)
        body = "## Verify\nERR_42 배포 확인\n" + "점검 🌱 " * 75 + "\n"
        source.write_bytes(("---\nkey: PRIVATE\n---\n# Release\n" + body).encode())
        (root / "docs/other.md").write_text("# PRIVATE\n", encoding="utf-8")
        asyncio.run(run())
