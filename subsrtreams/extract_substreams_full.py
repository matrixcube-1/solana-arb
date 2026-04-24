"""
Extraction maximale Substreams / Firehose orientée Solana + gRPC + arbitrage.
Cibles: docs.substreams.dev, GitHub streamingfast, substreams.streamingfast.io
"""
import sys, json, re, os
sys.path.insert(0, r'c:\Workspace\solana-arb')
sys.path.insert(0, r'c:\Workspace\solana-arb\flashloan_solana_kamino')
from jina_reader_client import extract_full

OUT = r"c:\Workspace\solana-arb\subsrtreams"

# ──────────────────────────────────────────────────────────────────────────
# SOURCES CIBLES — orientées Solana / gRPC / real-time / arbitrage
# ──────────────────────────────────────────────────────────────────────────
SOURCES = [
    # ── docs.substreams.dev ─────────────────────────────────────────────
    ("docs:intro",           "https://docs.substreams.dev/"),
    ("docs:getting-started", "https://docs.substreams.dev/getting-started"),
    ("docs:chains-endpoints","https://docs.substreams.dev/reference-material/chains-and-endpoints"),
    ("docs:core-concepts",   "https://docs.substreams.dev/reference-material/core-concepts"),
    ("docs:manifest",        "https://docs.substreams.dev/reference-material/manifest-and-components"),
    ("docs:cli-reference",   "https://docs.substreams.dev/reference-material/command-line-interface"),
    ("docs:operators",       "https://docs.substreams.dev/reference-material/operators"),
    ("docs:dev-tools",       "https://docs.substreams.dev/reference-material/development-tools"),
    ("docs:sink-subgraph",   "https://docs.substreams.dev/how-to-guides/sinks"),
    ("docs:publish-pkg",     "https://docs.substreams.dev/how-to-guides/publish-package"),
    ("docs:develop-own",     "https://docs.substreams.dev/how-to-guides/develop-your-own-substreams"),
    ("docs:composing",       "https://docs.substreams.dev/how-to-guides/composing-substreams"),
    ("docs:changelog",       "https://docs.substreams.dev/reference-material/change-log"),

    # ── substreams.streamingfast.io — Solana tutorials ──────────────────
    ("sf:solana-intro",         "https://substreams.streamingfast.io/tutorials/solana"),
    ("sf:solana-token-tracker", "https://substreams.streamingfast.io/tutorials/solana/token-tracker"),
    ("sf:solana-dex-trades",    "https://substreams.streamingfast.io/tutorials/solana/dex-trades"),
    ("sf:solana-account",       "https://substreams.streamingfast.io/tutorials/solana/account-changes"),
    ("sf:rust-module",          "https://substreams.streamingfast.io/developers-guide/modules/types"),
    ("sf:rust-handlers",        "https://substreams.streamingfast.io/developers-guide/modules/module-handlers"),
    ("sf:protobuf",             "https://substreams.streamingfast.io/developers-guide/creating-protobuf-schemas"),
    ("sf:graph-node-sink",      "https://substreams.streamingfast.io/consume/graph-node"),
    ("sf:sql-sink",             "https://substreams.streamingfast.io/consume/sql-sink"),
    ("sf:key-value-sink",       "https://substreams.streamingfast.io/consume/kv-sink"),
    ("sf:authentication",       "https://substreams.streamingfast.io/reference-and-specs/authentication"),
    ("sf:chains-endpoints",     "https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints"),
    ("sf:reliability-guarantees","https://substreams.streamingfast.io/reference-and-specs/reliability-guarantees"),
    ("sf:packages",             "https://substreams.streamingfast.io/reference-and-specs/packages"),
    ("sf:manifests",            "https://substreams.streamingfast.io/reference-and-specs/manifests"),
    ("sf:faq",                  "https://substreams.streamingfast.io/reference-and-specs/faq"),

    # ── GitHub streamingfast/substreams ─────────────────────────────────
    ("gh:substreams-readme",    "https://github.com/streamingfast/substreams"),
    ("gh:substreams-faq",       "https://raw.githubusercontent.com/streamingfast/substreams/develop/docs/new/references/faq.md"),
    ("gh:substreams-solana-tutorial", "https://raw.githubusercontent.com/streamingfast/substreams/develop/docs/new/how-to-guides/develop-your-own-substreams/solana/token-tracker/token-tracker.md"),

    # ── GitHub streamingfast/substreams-rs (Rust SDK) ───────────────────
    ("gh:substreams-rs",        "https://github.com/streamingfast/substreams-rs"),
    ("gh:substreams-rs-readme", "https://raw.githubusercontent.com/streamingfast/substreams-rs/develop/README.md"),
    ("gh:substreams-rs-cargo",  "https://raw.githubusercontent.com/streamingfast/substreams-rs/develop/Cargo.toml"),
    ("gh:substreams-rs-lib",    "https://raw.githubusercontent.com/streamingfast/substreams-rs/develop/src/lib.rs"),

    # ── GitHub streamingfast/substreams-solana (Solana-specific SDK) ────
    ("gh:substreams-solana",         "https://github.com/streamingfast/substreams-solana"),
    ("gh:substreams-solana-readme",  "https://raw.githubusercontent.com/streamingfast/substreams-solana/master/README.md"),
    ("gh:substreams-solana-proto",   "https://raw.githubusercontent.com/streamingfast/substreams-solana/master/proto/sf/solana/type/v1/type.proto"),
    ("gh:substreams-solana-lib",     "https://raw.githubusercontent.com/streamingfast/substreams-solana/master/src/lib.rs"),

    # ── GitHub streamingfast/substreams-solana-spl-token ─────────────────
    ("gh:spl-token",            "https://github.com/streamingfast/substreams-solana-spl-token"),

    # ── GitHub streamingfast/substreams-solana-devenv ────────────────────
    ("gh:solana-devenv",        "https://github.com/streamingfast/substreams-solana-devenv"),

    # ── Firehose Solana ──────────────────────────────────────────────────
    ("fh:architecture",         "https://firehose.streamingfast.io/firehose/architecture"),
    ("fh:deployment",           "https://firehose.streamingfast.io/firehose/overview"),
    ("fh:overview",             "https://firehose.streamingfast.io/introduction/firehose-overview"),
    ("fh:prereqs",              "https://firehose.streamingfast.io/introduction/prerequisites"),
    ("fh:design-principles",    "https://firehose.streamingfast.io/integrate-new-chains/design-principles"),

    # ── Blog StreamingFast Solana ─────────────────────────────────────────
    ("blog:solana-substreams",  "https://www.streamingfast.io/blog/the-graph-now-supports-solana-with-substreams"),

    # ── Protobuf types Solana (firehose-solana) ───────────────────────────
    ("gh:firehose-solana",      "https://github.com/streamingfast/firehose-solana"),
    ("gh:firehose-solana-proto","https://raw.githubusercontent.com/streamingfast/firehose-solana/develop/proto/sf/solana/type/v1/type.proto"),

    # ── Yellowstone gRPC (Solana Geyser) — comparaison ───────────────────
    ("qs:yellowstone-grpc",     "https://www.quicknode.com/docs/solana/yellowstone-grpc/overview"),

    # ── npm substreams ────────────────────────────────────────────────────
    ("npm:substreams",          "https://www.npmjs.com/package/@substreams/core"),
    ("npm:substreams-sink",     "https://www.npmjs.com/package/@substreams/sink"),
]

def fetch(label, url, timeout=45):
    print(f"  [{label}]")
    try:
        r = extract_full(url, response_format="markdown", timeout=timeout)
        c = ""
        if isinstance(r, dict):
            c = r.get("data", {}).get("content", "") if "data" in r else r.get("content", "")
        if not c or len(c.strip()) < 80:
            print(f"    ⚠ vide ({len(c)} chars)")
            return label, url, ""
        print(f"    ✓ {len(c):,} chars")
        return label, url, c
    except Exception as e:
        print(f"    ✗ {str(e)[:70]}")
        return label, url, ""

def main():
    print("=" * 70)
    print("EXTRACTION SUBSTREAMS / FIREHOSE — SOLANA + gRPC + REAL-TIME")
    print("=" * 70)
    print(f"Total sources: {len(SOURCES)}\n")

    results = []
    for label, url in SOURCES:
        lbl, u, content = fetch(label, url)
        results.append({"label": lbl, "url": u, "content": content, "chars": len(content)})

    ok  = [r for r in results if r["content"]]
    bad = [r for r in results if not r["content"]]
    print(f"\nRésultats: {len(ok)}/{len(results)} sources avec contenu")
    total_chars = sum(r["chars"] for r in ok)
    print(f"Volume total: {total_chars:,} chars (~{total_chars//1024} KB)")

    # Sauvegarder JSON brut
    raw_file = os.path.join(OUT, "substreams_raw_full.json")
    with open(raw_file, 'w', encoding='utf-8') as f:
        json.dump(results, f, indent=2, ensure_ascii=False)
    print(f"\n→ JSON brut: {raw_file}")

    if bad:
        print(f"\nÉchecs ({len(bad)}):")
        for r in bad:
            print(f"  ✗ [{r['label']}] {r['url'][:60]}")

    return results

if __name__ == "__main__":
    results = main()
    # Sauvegarder pour usage par le script de consolidation
    with open(os.path.join(OUT, "_extraction_results.json"), 'w', encoding='utf-8') as f:
        json.dump(results, f, indent=2, ensure_ascii=False)
    print("\nRésultats intermédiaires sauvegardés.")
