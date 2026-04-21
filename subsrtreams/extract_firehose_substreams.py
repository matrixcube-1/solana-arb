"""
Extraction de la documentation Firehose et Substreams via API Jina Reader
"""

import sys
sys.path.insert(0, r'c:\Workspace\solana-arb')

from jina_reader_client import jina_client, extract_full
import json
from urllib.parse import urljoin, urlparse

# Sites à extraire avec leurs pages principales
SITES = {
    "firehose": {
        "base_url": "https://firehose.streamingfast.io/",
        "pages": [
            "https://firehose.streamingfast.io/",
            "https://firehose.streamingfast.io/docs/",
            "https://firehose.streamingfast.io/docs/ethereum",
            "https://firehose.streamingfast.io/docs/near",
            "https://firehose.streamingfast.io/docs/solana",
            "https://firehose.streamingfast.io/docs/cosmos",
            "https://firehose.streamingfast.io/docs/aptos",
            "https://firehose.streamingfast.io/docs/arbitrum",
            "https://firehose.streamingfast.io/docs/optimism",
            "https://firehose.streamingfast.io/docs/polygon",
            "https://firehose.streamingfast.io/docs/bnb",
            "https://firehose.streamingfast.io/docs/fantom",
            "https://firehose.streamingfast.io/docs/avalanche",
            "https://firehose.streamingfast.io/docs/base",
            "https://firehose.streamingfast.io/docs/operator",
            "https://firehose.streamingfast.io/docs/develop",
            "https://firehose.streamingfast.io/docs/reference",
        ]
    },
    "substreams": {
        "base_url": "https://docs.substreams.dev/",
        "pages": [
            "https://docs.substreams.dev/",
            "https://docs.substreams.dev/docs/",
            "https://docs.substreams.dev/docs/getting-started",
            "https://docs.substreams.dev/docs/concepts",
            "https://docs.substreams.dev/docs/modules",
            "https://docs.substreams.dev/docs/sinks",
            "https://docs.substreams.dev/docs/sink-files",
            "https://docs.substreams.dev/docs/sink-kv",
            "https://docs.substreams.dev/docs/sink-sql",
            "https://docs.substreams.dev/docs/sink-subgraph",
            "https://docs.substreams.dev/docs/sink-prometheus",
            "https://docs.substreams.dev/docs/sink-elasticsearch",
            "https://docs.substreams.dev/docs/sink-bigquery",
            "https://docs.substreams.dev/docs/cookbook",
            "https://docs.substreams.dev/docs/reference/manifest",
            "https://docs.substreams.dev/docs/reference/protobuf",
            "https://docs.substreams.dev/docs/reference/rust",
            "https://docs.substreams.dev/docs/reference/cli",
            "https://docs.substreams.dev/docs/reference/graphql",
            "https://docs.substreams.dev/docs/tutorials",
            "https://docs.substreams.dev/docs/faq",
        ]
    }
}

def extract_page(url: str, format: str = "markdown") -> dict:
    """Extrait une page avec l'API Jina"""
    print(f"  [JINA] Extraction: {url}")
    try:
        result = extract_full(url, response_format=format, timeout=60)
        print(f"    ✓ Extrait avec succès")
        return {
            "url": url,
            "success": True,
            "data": result
        }
    except Exception as e:
        print(f"    ✗ Erreur: {e}")
        return {
            "url": url,
            "success": False,
            "error": str(e)
        }

def extract_site(site_name: str, site_config: dict) -> tuple:
    """Extrait tout un site"""
    print(f"\n{'='*70}")
    print(f"EXTRACTION: {site_name.upper()}")
    print(f"Base URL: {site_config['base_url']}")
    print(f"{'='*70}")
    
    results = []
    for page in site_config['pages']:
        result = extract_page(page, format="markdown")
        results.append(result)
    
    return results, site_config['base_url']

def generate_markdown(results: list, site_name: str, base_url: str) -> str:
    """Génère un document Markdown consolidé"""
    lines = [
        f"# {site_name.upper()} Documentation",
        "",
        f"> **Source**: {base_url}",
        f"> **Extraction**: API Jina Reader (https://r.jina.ai)",
        f"> **Date**: 20 Avril 2026",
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
        if not path or path == 'docs':
            section_title = "Overview"
        else:
            # Extraire le dernier segment ou formatter le chemin
            parts = path.split('/')
            if 'docs' in parts:
                parts = parts[parts.index('docs')+1:]
            section_title = ' / '.join(p.replace('-', ' ').replace('_', ' ').title() for p in parts if p)
            if not section_title:
                section_title = "Overview"
        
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
            
            if title and title != section_title and title not in section_title:
                lines.append(f"\n## {title}\n")
            
            if content:
                lines.append(content)
            else:
                lines.append("*Pas de contenu extrait*")
        else:
            lines.append(str(data))
        
        lines.append("\n")
    
    lines.append("\n---\n")
    lines.append(f"\n*Documentation {site_name.upper()} extraite via API Jina Reader*\n")
    
    return "\n".join(lines)

def main():
    print("=" * 70)
    print("EXTRACTION DOCUMENTATION FIREHOSE + SUBSTREAMS")
    print("Via API Jina Reader")
    print("=" * 70)
    
    all_results = {}
    
    for site_name, site_config in SITES.items():
        results, base_url = extract_site(site_name, site_config)
        all_results[site_name] = {
            "results": results,
            "base_url": base_url
        }
        
        # Sauvegarder JSON brut
        json_file = rf"c:\Workspace\solana-arb\{site_name}_docs_raw.json"
        with open(json_file, 'w', encoding='utf-8') as f:
            json.dump(results, f, indent=2, ensure_ascii=False)
        print(f"\n  → Données brutes sauvegardées: {json_file}")
        
        # Générer et sauvegarder Markdown
        md_content = generate_markdown(results, site_name, base_url)
        md_file = rf"c:\Workspace\solana-arb\{site_name}_documentation.md"
        with open(md_file, 'w', encoding='utf-8') as f:
            f.write(md_content)
        print(f"  → Documentation sauvegardée: {md_file}")
        
        # Résumé
        successful = sum(1 for r in results if r["success"])
        failed = len(results) - successful
        print(f"\n  Résumé {site_name}:")
        print(f"    - Total pages: {len(results)}")
        print(f"    - Succès: {successful}")
        print(f"    - Échecs: {failed}")
    
    print("\n" + "=" * 70)
    print("EXTRACTION COMPLÈTE")
    print("=" * 70)
    
    for site_name, data in all_results.items():
        successful = sum(1 for r in data["results"] if r["success"])
        total = len(data["results"])
        print(f"\n{site_name.upper()}:")
        print(f"  - {successful}/{total} pages extraites")
        print(f"  - Fichiers: {site_name}_documentation.md + {site_name}_docs_raw.json")

if __name__ == "__main__":
    main()
