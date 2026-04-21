"""
Extraction Kamino — fichiers manquants via jsdelivr CDN + npm
(raw.githubusercontent.com /src/ paths sont bloqués par Jina)
"""

import sys
sys.path.insert(0, r'c:\Workspace\solana-arb')

from jina_reader_client import jina_client, extract_full
import json, re

# jsdelivr CDN permet d'accéder aux fichiers npm publiés
# Package npm: @kamino-finance/klend-sdk
CDN_PAGES = [
    # Flash loan instructions via jsdelivr
    ("FL: flashBorrowReserveLiquidity", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/idl_codegen/instructions/flashBorrowReserveLiquidity.js"),
    ("FL: flashRepayReserveLiquidity", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/idl_codegen/instructions/flashRepayReserveLiquidity.js"),
    ("FL: borrowObligationLiquidity", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/idl_codegen/instructions/borrowObligationLiquidity.js"),
    ("FL: repayObligationLiquidity", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/idl_codegen/instructions/repayObligationLiquidity.js"),
    # Utils
    ("Utils: transactions", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/utils/transactions.js"),
    ("Utils: rpc", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/utils/rpc.js"),
    # Index exports
    ("SDK: index", "https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/dist/index.js"),
    # Package info
    ("npm: package info", "https://registry.npmjs.org/@kamino-finance/klend-sdk/latest"),
    # jsDelivr file browser (liste les fichiers du package)
    ("jsdelivr: file list", "https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk"),
    # Exemple flash loan cherché via npmjs
    ("npmjs: klend-sdk", "https://www.npmjs.com/package/@kamino-finance/klend-sdk"),
    # Kamino docs SDK page via proxy
    ("Kamino docs: SDK contracts", "https://docs.kamino.finance/build-on-kamino/sdk-and-smart-contracts"),
    ("Kamino docs: multiply flash", "https://docs.kamino.finance/products/multiply/how-it-works"),
    ("Kamino docs: litepaper", "https://docs.kamino.finance/kamino-lend-litepaper"),
]

def extract_page(label: str, url: str) -> dict:
    print(f"  [JINA] {label}")
    try:
        result = extract_full(url, response_format="markdown", timeout=45)
        content = ""
        if isinstance(result, dict):
            content = result.get("data", {}).get("content", "") if "data" in result else result.get("content", "")
        if "not available in your region" in content.lower() or len(content.strip()) < 100:
            print(f"    ⚠ vide/bloqué ({len(content)} chars)")
            return {"label": label, "url": url, "success": False, "content": ""}
        print(f"    ✓ {len(content)} chars")
        return {"label": label, "url": url, "success": True, "content": content}
    except Exception as e:
        print(f"    ✗ {str(e)[:70]}")
        return {"label": label, "url": url, "success": False, "content": "", "error": str(e)}

def main():
    print("=" * 70)
    print("EXTRACTION KAMINO — CDN / NPM / DOCS SUPPLEMENTAIRES")
    print("=" * 70)

    results = []
    for label, url in CDN_PAGES:
        r = extract_page(label, url)
        results.append(r)

    successful = [r for r in results if r["success"]]
    print(f"\nRésultats: {len(successful)}/{len(results)} sources")

    # Charger les résultats existants
    existing_file = r"c:\Workspace\solana-arb\kamino_docs_raw.json"
    try:
        with open(existing_file, 'r', encoding='utf-8') as f:
            existing = json.load(f)
    except:
        existing = []

    # Merger
    all_results = existing + results
    with open(existing_file, 'w', encoding='utf-8') as f:
        json.dump(all_results, f, indent=2, ensure_ascii=False, default=str)
    print(f"\n→ JSON brut mis à jour: {existing_file} ({len(all_results)} total)")

    # Régénérer les fichiers finaux
    md_lines = [
        "# Kamino Finance — Flash Loan & Deployment Complete Reference",
        "",
        "> **Source**: https://github.com/Kamino-Finance/klend-sdk + https://docs.kamino.finance/",
        "> **Extraction**: API Jina Reader (https://r.jina.ai)",
        "> **Date**: 21 Avril 2026",
        "> **Contenu**: Flash Loans, KLend SDK TypeScript, Deployment, Instructions",
        "",
        "---",
        "",
        "## Programme IDs (Solana Mainnet)",
        "",
        "| Composant | Address |",
        "|-----------|---------|",
        "| KLend Program | `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` |",
        "| Main Market | `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` |",
        "| Devnet Staging | `SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh` |",
        "",
        "## Flash Loan Discriminators",
        "",
        "| Instruction | Discriminator (bytes hex) |",
        "|-------------|--------------------------|",
        "| `flash_borrow_reserve_liquidity` | `[0x87, 0xe7, 0x34, 0xa7, 0x07, 0x34, 0xd4, 0xc1]` |",
        "| `flash_repay_reserve_liquidity` | `[0xb9, 0x75, 0x00, 0xcb, 0x60, 0xf5, 0xb4, 0xba]` |",
        "",
        "## Flash Loan Fees",
        "",
        "- **Fee**: 9 bps (0.09%) du montant emprunté",
        "- **borrowIxIndex**: index de l'instruction flash_borrow dans la transaction (requis pour flash_repay)",
        "",
        "---",
        "",
    ]

    # Ajouter tous les contenus réussis
    for r in all_results:
        content = ""
        label = r.get("label", r.get("url", ""))
        url = r.get("url", "")

        if isinstance(r.get("data"), dict):
            d = r["data"]
            content = d.get("data", {}).get("content", "") if "data" in d else d.get("content", "")
        elif r.get("content"):
            content = r["content"]

        if not content or len(content.strip()) < 200:
            continue
        if "not available in your region" in content.lower():
            continue

        md_lines.append(f"\n---\n\n# {label}\n")
        md_lines.append(f"**Source**: `{url}`\n")
        md_lines.append(content)
        md_lines.append("")

    md_lines.append("\n---\n*Documentation Kamino Flash Loan extraite via API Jina Reader*\n")

    md_file = r"c:\Workspace\solana-arb\kamino_flashloan_documentation.md"
    with open(md_file, 'w', encoding='utf-8') as f:
        f.write("\n".join(md_lines))
    print(f"→ Markdown: {md_file}")

    # JS file — tous les TS/JS sources + snippets
    js_lines = [
        "// ================================================================",
        "// Kamino Finance — Flash Loan JavaScript/TypeScript Reference",
        "// Source: https://github.com/Kamino-Finance/klend-sdk",
        "// Extraction: API Jina Reader — 21 Avril 2026",
        "// ================================================================",
        "//",
        "// PROGRAM IDs MAINNET:",
        "//   KLend:  KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
        "//   Market: 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF",
        "//   Devnet: SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh",
        "//",
        "// FLASH LOAN:",
        "//   Fee: 9 bps (0.09%)",
        "//   flash_borrow disc: [0x87,0xe7,0x34,0xa7,0x07,0x34,0xd4,0xc1]",
        "//   flash_repay disc:  [0xb9,0x75,0x00,0xcb,0x60,0xf5,0xb4,0xba]",
        "// ================================================================",
        "",
    ]

    for r in all_results:
        content = ""
        label = r.get("label", r.get("url", ""))
        url = r.get("url", "")

        if isinstance(r.get("data"), dict):
            d = r["data"]
            content = d.get("data", {}).get("content", "") if "data" in d else d.get("content", "")
        elif r.get("content"):
            content = r["content"]

        if not content or len(content.strip()) < 100:
            continue
        if "not available in your region" in content.lower():
            continue

        # Fichiers TS/JS source directs
        if url.endswith('.ts') or url.endswith('.js'):
            js_lines.append(f"\n// ================================================================")
            js_lines.append(f"// {label}")
            js_lines.append(f"// {url}")
            js_lines.append(f"// ================================================================\n")
            clean = re.sub(r'^```[a-z]*\n', '', content, flags=re.MULTILINE)
            clean = re.sub(r'\n```\s*$', '', clean, flags=re.MULTILINE)
            js_lines.append(clean)

        # Extraire snippets code des docs markdown
        snippets = re.findall(
            r'```(?:javascript|typescript|js|ts|jsx|tsx)?\n(.*?)```',
            content, re.DOTALL
        )
        if snippets and not (url.endswith('.ts') or url.endswith('.js')):
            js_lines.append(f"\n// === SNIPPETS FROM: {label} ===\n// {url}\n")
            for i, s in enumerate(snippets):
                s = s.strip()
                if len(s) > 50:
                    js_lines.append(f"// --- Snippet {i+1} ---")
                    js_lines.append(s)
                    js_lines.append("")

    js_file = r"c:\Workspace\solana-arb\kamino_flashloan_reference.js"
    with open(js_file, 'w', encoding='utf-8') as f:
        f.write("\n".join(js_lines))
    print(f"→ JS Reference: {js_file}")

    # Taille finale
    import os
    md_size = os.path.getsize(md_file) / 1024
    js_size = os.path.getsize(js_file) / 1024
    print(f"\nTailles finales:")
    print(f"  kamino_flashloan_documentation.md  {md_size:.1f} KB")
    print(f"  kamino_flashloan_reference.js       {js_size:.1f} KB")

if __name__ == "__main__":
    main()
