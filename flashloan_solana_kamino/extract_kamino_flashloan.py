"""
Extraction de la documentation Kamino Flash Loan via API Jina Reader
Cible: https://docs.kamino.finance/ — tout ce qui est lié aux flash loans + deployment
"""

import sys
sys.path.insert(0, r'c:\Workspace\solana-arb')

from jina_reader_client import jina_client, extract_full
import json
from urllib.parse import urlparse

# Pages Kamino ciblées — flash loans, deployment, SDK, KLend
PAGES_TO_EXTRACT = [
    # Developer docs kamino.com/build (vraie doc dev)
    "https://kamino.com/build",
    "https://kamino.com/build/borrow",
    "https://kamino.com/build/borrow/operations",
    "https://kamino.com/build/borrow/operations/advanced-concepts/flash-loans",
    "https://kamino.com/build/borrow/getting-started",
    "https://kamino.com/build/borrow/getting-started/deployment",
    "https://kamino.com/build/borrow/getting-started/setup",
    "https://kamino.com/build/borrow/getting-started/installation",
    "https://kamino.com/build/borrow/sdk",
    "https://kamino.com/build/borrow/smart-contracts",
    "https://kamino.com/build/borrow/operations/borrow",
    "https://kamino.com/build/borrow/operations/repay",
    "https://kamino.com/build/borrow/operations/supply",
    "https://kamino.com/build/borrow/overview",
    # docs.kamino.finance (gitbook)
    "https://docs.kamino.finance/",
    "https://docs.kamino.finance/build-on-kamino/sdk-and-smart-contracts",
    "https://docs.kamino.finance/products/borrow-lend",
    "https://docs.kamino.finance/kamino-lend-litepaper",
    "https://docs.kamino.finance/products/multiply/how-it-works",
    # GitHub klend-sdk
    "https://github.com/Kamino-Finance/klend-sdk",
    "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/README.md",
    "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/examples/flash_loan_example.ts",
    "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/market.ts",
]

def extract_page(url: str, fmt: str = "markdown") -> dict:
    print(f"  [JINA] {url}")
    try:
        result = extract_full(url, response_format=fmt, timeout=60)
        content = ""
        if isinstance(result, dict):
            if "data" in result:
                content = result["data"].get("content", "")
            else:
                content = result.get("content", "")
        success = bool(content and len(content.strip()) > 100)
        status = "✓" if success else "⚠ (vide)"
        print(f"    {status} — {len(content)} chars")
        return {"url": url, "success": success, "data": result, "content_len": len(content)}
    except Exception as e:
        print(f"    ✗ Erreur: {e}")
        return {"url": url, "success": False, "error": str(e), "content_len": 0}

def get_content(result: dict) -> tuple:
    """Retourne (title, content) depuis un résultat Jina"""
    data = result.get("data", {})
    if isinstance(data, dict):
        if "data" in data:
            inner = data["data"]
            return inner.get("title", ""), inner.get("content", "")
        return data.get("title", ""), data.get("content", "")
    return "", ""

def generate_markdown(results: list) -> str:
    lines = [
        "# Kamino Finance — Flash Loan & Deployment Documentation",
        "",
        "> **Source**: https://docs.kamino.finance/",
        "> **Extraction**: API Jina Reader (https://r.jina.ai)",
        "> **Date**: 21 Avril 2026",
        "> **Focus**: Flash Loans, KLend SDK, Deployment, Instructions",
        "",
        "---",
        "",
    ]

    for result in results:
        if not result["success"]:
            continue  # skip les pages vides/erreurs

        url = result["url"]
        title, content = get_content(result)

        path = urlparse(url).path.strip("/")
        if not path:
            section = "Overview"
        else:
            parts = path.split("/")
            section = " / ".join(p.replace("-", " ").replace("_", " ").title() for p in parts if p)

        lines.append(f"\n---\n")
        lines.append(f"\n# {section}\n")
        lines.append(f"**Source**: {url}\n")
        if title and title.lower() not in section.lower():
            lines.append(f"\n## {title}\n")
        lines.append("")
        if content:
            lines.append(content)
        else:
            lines.append("*Pas de contenu extrait*")
        lines.append("")

    lines.append("\n---\n")
    lines.append("*Documentation Kamino Flash Loan extraite via API Jina Reader*\n")
    return "\n".join(lines)

def generate_js_reference(results: list) -> str:
    """Extrait tous les blocs de code JS/TS trouvés dans les pages"""
    import re
    lines = [
        "// Kamino Finance — Flash Loan JavaScript/TypeScript Reference",
        "// Source: https://docs.kamino.finance/",
        "// Extraction: API Jina Reader — 21 Avril 2026",
        "// Focus: Flash Loans, KLend SDK, Deployment",
        "",
        "// ============================================================",
        "// TABLE DES MATIÈRES",
        "// ============================================================",
        "// 1. Installation & Setup",
        "// 2. Flash Loan — Borrow & Repay",
        "// 3. KLend SDK Usage",
        "// 4. Deployment Instructions",
        "// 5. Code Snippets extraits de la documentation",
        "// ============================================================",
        "",
    ]

    section_num = 5
    for result in results:
        if not result["success"]:
            continue
        url = result["url"]
        title, content = get_content(result)
        if not content:
            continue

        # Extraire les blocs de code JS/TS/JSON
        code_blocks = re.findall(r'```(?:javascript|typescript|js|ts|jsx|tsx|json|bash|shell|sh)?\n(.*?)```', content, re.DOTALL)
        
        if code_blocks:
            path = urlparse(url).path.strip("/") or "overview"
            lines.append(f"\n// ============================================================")
            lines.append(f"// Section {section_num}: {url}")
            lines.append(f"// ============================================================\n")
            
            for i, block in enumerate(code_blocks):
                block = block.strip()
                if block and len(block) > 20:
                    lines.append(f"// --- Snippet {section_num}.{i+1} ---")
                    lines.append(block)
                    lines.append("")
            
            section_num += 1

    return "\n".join(lines)

def main():
    print("=" * 70)
    print("EXTRACTION KAMINO FLASH LOAN DOCUMENTATION")
    print("Via API Jina Reader")
    print("=" * 70)
    print(f"Total pages à extraire: {len(PAGES_TO_EXTRACT)}")
    print()

    results = []
    for url in PAGES_TO_EXTRACT:
        result = extract_page(url)
        results.append(result)

    # Stats
    successful = [r for r in results if r["success"]]
    failed = [r for r in results if not r["success"]]

    print(f"\n{'='*70}")
    print(f"Résultats: {len(successful)}/{len(results)} pages avec contenu")

    # Sauvegarder JSON brut
    json_file = r"c:\Workspace\solana-arb\kamino_docs_raw.json"
    with open(json_file, 'w', encoding='utf-8') as f:
        json.dump(results, f, indent=2, ensure_ascii=False)
    print(f"\n→ Données brutes: {json_file}")

    # Générer Markdown
    md_content = generate_markdown(results)
    md_file = r"c:\Workspace\solana-arb\kamino_flashloan_documentation.md"
    with open(md_file, 'w', encoding='utf-8') as f:
        f.write(md_content)
    print(f"→ Documentation MD: {md_file}")

    # Générer JS reference
    js_content = generate_js_reference(results)
    js_file = r"c:\Workspace\solana-arb\kamino_flashloan_reference.js"
    with open(js_file, 'w', encoding='utf-8') as f:
        f.write(js_content)
    print(f"→ Référence JS: {js_file}")

    # Pages réussies
    print(f"\nPages avec contenu ({len(successful)}):")
    for r in successful:
        print(f"  ✓ {r['url']} ({r['content_len']} chars)")

    if failed:
        print(f"\nPages sans contenu ({len(failed)}):")
        for r in failed:
            err = r.get("error", "vide")
            print(f"  ✗ {r['url']} — {err[:60]}")

if __name__ == "__main__":
    main()
