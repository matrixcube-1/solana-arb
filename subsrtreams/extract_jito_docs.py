"""
Extraction de la documentation Jito (docs.jito.wtf) via API Jina Reader
"""

import sys
sys.path.insert(0, r'c:\Workspace\solana-arb')

from jina_reader_client import jina_client, extract_url, extract_full
import json
from urllib.parse import urljoin, urlparse
import re

BASE_URL = "https://docs.jito.wtf"

# Pages principales à extraire
PAGES_TO_EXTRACT = [
    "https://docs.jito.wtf/",
    "https://docs.jito.wtf/lowlatencytxnsend/",
    "https://docs.jito.wtf/jitoshield/",
    "https://docs.jito.wtf/jitosol/",
    "https://docs.jito.wtf/stakenet/",
    "https://docs.jito.wtf/jito-relayer/",
    "https://docs.jito.wtf/jito-solana/",
    "https://docs.jito.wtf/jito-block-engine/",
    "https://docs.jito.wtf/jito-bundle-api/",
    "https://docs.jito.wtf/jito-searcher/",
    "https://docs.jito.wtf/jito-avs/",
    "https://docs.jito.wtf/run-jito-solana/",
    "https://docs.jito.wtf/run-jito-relayer/",
    "https://docs.jito.wtf/searcher-resources/",
    "https://docs.jito.wtf/mev-payment/",
    "https://docs.jito.wtf/tip-router/",
    "https://docs.jito.wtf/validator-resources/",
    "https://docs.jito.wtf/jips/",
]

def extract_page(url: str, format: str = "markdown") -> dict:
    """Extrait une page avec l'API Jina"""
    print(f"[JINA] Extraction: {url}")
    try:
        result = extract_full(url, response_format=format, timeout=60)
        print(f"  ✓ Extrait avec succès")
        return {
            "url": url,
            "success": True,
            "data": result
        }
    except Exception as e:
        print(f"  ✗ Erreur: {e}")
        return {
            "url": url,
            "success": False,
            "error": str(e)
        }

def main():
    print("=" * 70)
    print("EXTRACTION DOCUMENTATION JITO (docs.jito.wtf)")
    print("Via API Jina Reader")
    print("=" * 70)
    print()
    
    results = []
    
    for page in PAGES_TO_EXTRACT:
        result = extract_page(page, format="markdown")
        results.append(result)
        print()
    
    # Sauvegarder les résultats
    output_file = r"c:\Workspace\solana-arb\jito_docs_raw.json"
    with open(output_file, 'w', encoding='utf-8') as f:
        json.dump(results, f, indent=2, ensure_ascii=False)
    
    print(f"\nRésultats sauvegardés dans: {output_file}")
    
    # Générer le fichier markdown consolidé
    md_content = generate_markdown(results)
    md_file = r"c:\Workspace\solana-arb\jito_documentation.md"
    with open(md_file, 'w', encoding='utf-8') as f:
        f.write(md_content)
    
    print(f"Documentation Markdown sauvegardée dans: {md_file}")
    
    # Résumé
    successful = sum(1 for r in results if r["success"])
    failed = len(results) - successful
    print(f"\nRésumé:")
    print(f"  - Total pages: {len(results)}")
    print(f"  - Succès: {successful}")
    print(f"  - Échecs: {failed}")

def generate_markdown(results: list) -> str:
    """Génère un document Markdown consolidé"""
    lines = [
        "# Jito Documentation",
        "",
        "> **Source**: https://docs.jito.wtf/",
        "> **Extraction**: API Jina Reader (https://r.jina.ai)",
        "> **Date**: 20 Avril 2026",
        "",
        "---",
        "",
    ]
    
    for result in results:
        if not result["success"]:
            lines.append(f"\n## [ERREUR] {result['url']}\n")
            lines.append(f"Erreur: {result.get('error', 'Unknown')}\n")
            continue
        
        data = result["data"]
        url = result["url"]
        
        # Titre de section basé sur l'URL
        path = urlparse(url).path.strip('/')
        if not path:
            section_title = "Overview"
        else:
            section_title = path.replace('-', ' ').replace('/', ' / ').title()
        
        lines.append(f"\n---\n")
        lines.append(f"\n# {section_title}\n")
        lines.append(f"**Source**: {url}\n")
        lines.append(f"\n{'='*70}\n")
        
        # Contenu extrait
        if isinstance(data, dict):
            if "data" in data:
                content = data["data"].get("content", "")
                title = data["data"].get("title", "")
            else:
                content = data.get("content", "")
                title = data.get("title", "")
            
            if title and title != section_title:
                lines.append(f"\n## {title}\n")
            
            if content:
                lines.append(content)
            else:
                lines.append("*Pas de contenu extrait*")
        else:
            lines.append(str(data))
        
        lines.append("\n")
    
    lines.append("\n---\n")
    lines.append("\n*Documentation extraite via API Jina Reader*\n")
    
    return "\n".join(lines)

if __name__ == "__main__":
    main()
