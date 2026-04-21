"""
Extraction Kamino Flash Loan — Sources GitHub directes via Jina API
Le site kamino.com est géo-bloqué depuis l'Europe, on passe par raw GitHub.
"""

import sys
sys.path.insert(0, r'c:\Workspace\solana-arb')

from jina_reader_client import jina_client, extract_full
import json
from urllib.parse import urlparse
import re

# Sources raw GitHub Kamino — tout ce qui touche aux flash loans + deployment
PAGES_TO_EXTRACT = [
    # README et documentation principale
    ("README klend-sdk", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/README.md"),

    # Exemples flash loan
    ("Example: Flash Loan", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/examples/example_flash_loan.ts"),
    ("Example: Flash Loan v2", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/examples/flash_loan.ts"),
    ("Example: Borrow", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/examples/example_borrow.ts"),
    ("Example: Repay", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/examples/example_repay.ts"),
    ("Example: Deposit", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/examples/example_deposit.ts"),

    # Source SDK - classes principales
    ("SDK: market.ts", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/market.ts"),
    ("SDK: reserve.ts", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/reserve.ts"),
    ("SDK: obligation.ts", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/obligation.ts"),
    ("SDK: index.ts exports", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/index.ts"),

    # Instructions flash loan (IDL / instructions)
    ("Instructions: flash borrow", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/idl_codegen/instructions/flashBorrowReserveLiquidity.ts"),
    ("Instructions: flash repay", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/idl_codegen/instructions/flashRepayReserveLiquidity.ts"),
    ("Instructions: borrow", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/idl_codegen/instructions/borrowObligationLiquidity.ts"),
    ("Instructions: repay", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/idl_codegen/instructions/repayObligationLiquidity.ts"),
    ("Instructions: deposit", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/idl_codegen/instructions/depositReserveLiquidity.ts"),

    # Utils et helpers
    ("Utils: transactions", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/utils/transactions.ts"),
    ("Utils: rpc", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/utils/rpc.ts"),

    # Package.json (deps + scripts)
    ("package.json", "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/package.json"),

    # GitHub README page (riche en info)
    ("GitHub klend-sdk", "https://github.com/Kamino-Finance/klend-sdk"),

    # Klend programme Rust (IDL + programme ID)
    ("Program: Cargo.toml", "https://raw.githubusercontent.com/Kamino-Finance/klend/main/Cargo.toml"),
    ("Program: README", "https://raw.githubusercontent.com/Kamino-Finance/klend/main/README.md"),

    # docs.kamino.finance (certaines pages fonctionnent)
    ("Kamino Docs: Home", "https://docs.kamino.finance/"),
    ("Kamino Docs: Borrow-Lend", "https://docs.kamino.finance/products/borrow-lend"),
    ("Kamino Docs: SDK", "https://docs.kamino.finance/build-on-kamino/sdk-and-smart-contracts"),
]

def extract_page(label: str, url: str, fmt: str = "markdown") -> dict:
    print(f"  [JINA] {label}")
    print(f"         {url}")
    try:
        result = extract_full(url, response_format=fmt, timeout=45)
        content = ""
        if isinstance(result, dict):
            if "data" in result:
                content = result["data"].get("content", "")
            else:
                content = result.get("content", "")
        # Vérifier si géo-bloqué
        if "not available in your region" in content.lower() or len(content.strip()) < 200:
            print(f"    ⚠ géo-bloqué ou vide ({len(content)} chars)")
            return {"label": label, "url": url, "success": False, "content": content, "blocked": True}
        print(f"    ✓ {len(content)} chars")
        return {"label": label, "url": url, "success": True, "data": result, "content": content}
    except Exception as e:
        msg = str(e)[:80]
        print(f"    ✗ {msg}")
        return {"label": label, "url": url, "success": False, "error": msg, "content": ""}

def get_content(result: dict) -> str:
    return result.get("content", "")

def generate_markdown(results: list) -> str:
    lines = [
        "# Kamino Finance — Flash Loan & Deployment Complete Reference",
        "",
        "> **Source**: https://github.com/Kamino-Finance/klend-sdk + https://docs.kamino.finance/",
        "> **Extraction**: API Jina Reader (https://r.jina.ai)",
        "> **Date**: 21 Avril 2026",
        "> **Contenu**: Flash Loans, KLend SDK, Deployment, Instructions TypeScript/Rust",
        "",
        "---",
        "",
        "## Table des matières",
        "",
    ]
    
    # TOC
    for r in results:
        if r["success"]:
            lines.append(f"- [{r['label']}](#{r['label'].lower().replace(' ', '-').replace(':', '').replace('/', '-')})")
    lines.append("\n---\n")
    
    # Contenu
    for r in results:
        if not r["success"]:
            continue
        content = get_content(r)
        label = r["label"]
        url = r["url"]
        
        lines.append(f"\n---\n")
        lines.append(f"\n# {label}\n")
        lines.append(f"**Source**: `{url}`\n")
        lines.append("")
        lines.append(content)
        lines.append("")
    
    lines.append("\n---\n")
    lines.append("*Documentation Kamino Flash Loan extraite via API Jina Reader*\n")
    return "\n".join(lines)

def generate_js(results: list) -> str:
    """Génère le fichier JS avec tous les snippets + code source TypeScript"""
    lines = [
        "// ================================================================",
        "// Kamino Finance — Flash Loan JavaScript/TypeScript Reference",
        "// Source: https://github.com/Kamino-Finance/klend-sdk",
        "// Extraction: API Jina Reader — 21 Avril 2026",
        "// ================================================================",
        "//",
        "// CONTENU:",
        "// - Flash Loan Instructions (flashBorrowReserveLiquidity, flashRepayReserveLiquidity)",
        "// - KLend SDK Usage (market, reserve, obligation classes)",
        "// - Deployment Addresses (mainnet + devnet)",
        "// - Complete TypeScript source files",
        "//",
        "// PROGRAM IDs:",
        "// Mainnet: KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
        "// Market:  7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF",
        "// Devnet staging: SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh",
        "//",
        "// FLASH LOAN FEES: 9 bps (0.09%)",
        "// Flash borrow discriminator: [0x87,0xe7,0x34,0xa7,0x07,0x34,0xd4,0xc1]",
        "// Flash repay discriminator:  [0xb9,0x75,0x00,0xcb,0x60,0xf5,0xb4,0xba]",
        "// ================================================================",
        "",
    ]

    for r in results:
        if not r["success"]:
            continue
        content = get_content(r)
        label = r["label"]
        url = r["url"]

        # Pour les fichiers .ts/.js source, inclure directement
        if url.endswith('.ts') or url.endswith('.js'):
            lines.append(f"\n// ================================================================")
            lines.append(f"// FILE: {label}")
            lines.append(f"// URL: {url}")
            lines.append(f"// ================================================================\n")
            # Strip le markdown wrapper si présent
            clean = re.sub(r'^```[a-z]*\n', '', content, flags=re.MULTILINE)
            clean = re.sub(r'\n```$', '', clean, flags=re.MULTILINE)
            lines.append(clean)
            lines.append("")
        else:
            # Extraire les blocs de code JS/TS
            code_blocks = re.findall(
                r'```(?:javascript|typescript|js|ts|jsx|tsx|json|bash|sh|shell)?\n(.*?)```',
                content, re.DOTALL
            )
            if code_blocks:
                lines.append(f"\n// ================================================================")
                lines.append(f"// SNIPPETS FROM: {label}")
                lines.append(f"// URL: {url}")
                lines.append(f"// ================================================================\n")
                for i, block in enumerate(code_blocks):
                    block = block.strip()
                    if block and len(block) > 30:
                        lines.append(f"// --- Snippet {i+1} ---")
                        lines.append(block)
                        lines.append("")

    return "\n".join(lines)

def main():
    print("=" * 70)
    print("EXTRACTION KAMINO FLASH LOAN — SOURCES GITHUB")
    print("Via API Jina Reader")
    print("=" * 70)
    print(f"Total sources: {len(PAGES_TO_EXTRACT)}")
    print()

    results = []
    for label, url in PAGES_TO_EXTRACT:
        result = extract_page(label, url)
        results.append(result)
        print()

    successful = [r for r in results if r["success"]]
    failed = [r for r in results if not r["success"]]

    print(f"\n{'='*70}")
    print(f"Résultats: {len(successful)}/{len(results)} sources avec contenu")

    # JSON brut
    json_file = r"c:\Workspace\solana-arb\kamino_docs_raw.json"
    with open(json_file, 'w', encoding='utf-8') as f:
        json.dump(results, f, indent=2, ensure_ascii=False, default=str)
    print(f"→ Données brutes: {json_file}")

    # Markdown
    md_content = generate_markdown(results)
    md_file = r"c:\Workspace\solana-arb\kamino_flashloan_documentation.md"
    with open(md_file, 'w', encoding='utf-8') as f:
        f.write(md_content)
    print(f"→ Documentation MD: {md_file}")

    # JS Reference
    js_content = generate_js(results)
    js_file = r"c:\Workspace\solana-arb\kamino_flashloan_reference.js"
    with open(js_file, 'w', encoding='utf-8') as f:
        f.write(js_content)
    print(f"→ Référence JS: {js_file}")

    # Résumé
    total_chars = sum(len(r.get("content","")) for r in successful)
    print(f"\nVolume total extrait: {total_chars:,} caractères")
    print(f"\nPages réussies ({len(successful)}):")
    for r in successful:
        print(f"  ✓ [{r['label']}] {len(r.get('content',''))} chars")

    if failed:
        print(f"\nPages échouées ({len(failed)}):")
        for r in failed:
            reason = "géo-bloqué" if r.get("blocked") else r.get("error","")[:50]
            print(f"  ✗ [{r['label']}] {reason}")

if __name__ == "__main__":
    main()
