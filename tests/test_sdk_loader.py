#!/usr/bin/env python3
"""Contract tests for the LM Studio SDK advanced-load helper."""

import json
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parent.parent
LOADER = ROOT / "scripts" / "lmstudio_sdk_loader.mjs"


def test_dry_run_maps_4090_tps_load_config():
    """The helper maps every benchmarked 4090 flag to the official SDK config.

    Parameters: none.
    Returns: None.
    """
    print("parameters=none")
    result = subprocess.run(
        [
            "node", str(LOADER), "--dry-run",
            "--model", "qwen4-35b-a3b-uncensored-heretic-v3",
            "--identifier", "qwen4-35b-a3b",
            "--context-length", "131072",
            "--gpu", "max",
            "--parallel", "1",
            "--k-cache", "q8_0",
            "--v-cache", "q8_0",
            "--context-checkpoints", "4",
            "--eval-batch-size", "2048",
            "--physical-batch-size", "512",
            "--mtp",
            "--flash-attention",
            "--offload-kv-cache",
            "--no-gpu-strict-vram-cap",
            "--no-keep-model-in-memory",
        ],
        text=True,
        capture_output=True,
        check=False,
    )

    assert result.returncode == 0, result.stderr
    payload = json.loads(result.stdout)
    assert payload["model"] == "qwen4-35b-a3b-uncensored-heretic-v3"
    assert payload["identifier"] == "qwen4-35b-a3b"
    config = payload["config"]
    assert config["contextLength"] == 131072
    assert config["maxParallelPredictions"] == 1
    assert config["gpu"] == {"ratio": "max"}
    assert config["gpuStrictVramCap"] is False
    assert config["keepModelInMemory"] is False
    assert config["llamaKCacheQuantizationType"] == "q8_0"
    assert config["llamaVCacheQuantizationType"] == "q8_0"
    assert config["contextCheckpoints"] == 4
    assert config["evalBatchSize"] == 2048
    assert config["physicalBatchSize"] == 512
    assert config["speculativeDraftMtp"] is True
    assert config["flashAttention"] is True
    assert config["offloadKVCacheToGpu"] is True
    print(None)


def test_loader_searches_nested_standard_plugin_directories():
    """SDK discovery handles LM Studio's plugins/lmstudio/<plugin> layout."""
    source = LOADER.read_text(encoding="utf-8")
    assert "const visit = (directory, depth)" in source
    assert "visit(join(directory, entry.name), depth + 1)" in source
