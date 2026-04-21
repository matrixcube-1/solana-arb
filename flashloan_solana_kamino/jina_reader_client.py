"""
Jina Reader API Client - Extraction de sites web
API: https://r.jina.ai/docs
"""

import requests
from typing import Optional, Dict, Any, List, Union
from dataclasses import dataclass
from urllib.parse import quote


@dataclass
class JinaReaderConfig:
    """Configuration du client Jina Reader"""
    api_key: str
    base_url: str = "https://r.jina.ai"
    timeout: int = 30
    default_response_format: str = "content"  # content, markdown, html, text


class JinaReaderClient:
    """
    Client pour l'API Jina Reader - Extraction de contenu web
    
    Usage:
        client = JinaReaderClient("jina_ff51a0349674437c850ebecd57041f65RjrRBpiqVF5HTsX4dOFRaNysiA8g")
        result = client.extract("https://example.com")
    """
    
    def __init__(self, api_key: str, base_url: str = "https://r.jina.ai"):
        self.api_key = api_key
        self.base_url = base_url.rstrip("/")
        self.session = requests.Session()
        self.session.headers.update({
            "Authorization": f"Bearer {api_key}",
            "Accept": "application/json"
        })
    
    def extract(
        self,
        url: str,
        response_format: str = "content",
        timeout: Optional[int] = None,
        no_cache: bool = False,
        proxy: Optional[str] = None,
        target_selector: Optional[List[str]] = None,
        wait_for_selector: Optional[List[str]] = None,
        remove_selector: Optional[List[str]] = None,
        with_links_summary: bool = False,
        with_images_summary: bool = False,
        max_tokens: Optional[int] = None,
        **kwargs
    ) -> Dict[str, Any]:
        """
        Extrait le contenu d'une URL
        
        Args:
            url: URL du site à extraire
            response_format: content, markdown, html, text, pageshot, screenshot
            timeout: Timeout en secondes (max 180)
            no_cache: Ignorer le cache interne
            proxy: Proxy optionnel (code pays 2 lettres ou URL)
            target_selector: Sélecteurs CSS cibles
            wait_for_selector: Attendre ces éléments avant retour
            remove_selector: Supprimer ces éléments
            with_links_summary: Inclure résumé des liens
            with_images_summary: Inclure résumé des images
            max_tokens: Limite de tokens (min 500)
            
        Returns:
            Dict avec les clés: title, description, url, content, links, images, etc.
        """
        headers = {
            "X-Respond-With": response_format,
        }
        
        if no_cache:
            headers["X-No-Cache"] = "true"
        if timeout:
            headers["X-Timeout"] = str(min(timeout, 180))
        if proxy:
            headers["X-Proxy"] = proxy
        if max_tokens and max_tokens >= 500:
            headers["X-Max-Tokens"] = str(max_tokens)
        if with_links_summary:
            headers["X-With-links-Summary"] = "true"
        if with_images_summary:
            headers["X-With-Images-Summary"] = "true"
        if target_selector:
            headers["X-Target-Selector"] = ",".join(target_selector)
        if wait_for_selector:
            headers["X-Wait-For-Selector"] = ",".join(wait_for_selector)
        if remove_selector:
            headers["X-Remove-Selector"] = ",".join(remove_selector)
        
        # Headers supplémentaires via kwargs
        for key, value in kwargs.items():
            if value is not None:
                header_key = f"X-{key.replace('_', '-').title()}"
                headers[header_key] = str(value)
        
        encoded_url = quote(url, safe='')
        endpoint = f"/{encoded_url}"
        
        response = self.session.get(
            f"{self.base_url}{endpoint}",
            headers=headers,
            timeout=timeout or 30
        )
        response.raise_for_status()
        
        return response.json()
    
    def extract_simple(self, url: str, response_format: str = "content") -> str:
        """
        Extraction simplifiée - retourne juste le contenu texte
        
        Args:
            url: URL à extraire
            response_format: format de réponse (content, markdown, text)
            
        Returns:
            Contenu extrait sous forme de chaîne
        """
        result = self.extract(url, response_format=response_format)
        
        if "data" in result:
            data = result["data"]
            return data.get("content", "") or data.get("text", "") or data.get("markdown", "")
        
        return result.get("content", "") or result.get("text", "") or str(result)
    
    def extract_with_markdown(
        self,
        url: str,
        heading_style: str = "atx",  # atx ou setext
        bullet_marker: str = "-",    # -, +, *
        link_style: str = "inlined", # inlined, referenced, discarded
        **kwargs
    ) -> Dict[str, Any]:
        """
        Extraction avec options de formatage Markdown
        
        Args:
            url: URL à extraire
            heading_style: Style de titres (atx/setext)
            bullet_marker: Marqueur de listes (-, +, *)
            link_style: Style des liens (inlined/referenced/discarded)
            **kwargs: Options supplémentaires
            
        Returns:
            Résultat de l'extraction
        """
        headers = {
            "X-Respond-With": "markdown",
            "X-Md-Heading-Style": heading_style,
            "X-Md-Bullet-List-Marker": bullet_marker,
            "X-Md-Link-Style": link_style,
        }
        
        encoded_url = quote(url, safe='')
        endpoint = f"/{encoded_url}"
        
        response = self.session.get(
            f"{self.base_url}{endpoint}",
            headers=headers,
            timeout=kwargs.get("timeout", 30)
        )
        response.raise_for_status()
        
        return response.json()
    
    def search_and_extract(
        self,
        query: str,
        response_format: str = "content",
        **kwargs
    ) -> Dict[str, Any]:
        """
        Recherche et extraction via POST à l'endpoint racine
        
        Args:
            query: Requête de recherche ou URL
            response_format: Format de réponse
            **kwargs: Options supplémentaires
            
        Returns:
            Résultat de la recherche/extraction
        """
        headers = {
            "X-Respond-With": response_format,
        }
        
        if kwargs.get("no_cache"):
            headers["X-No-Cache"] = "true"
        
        data = {"url": query}
        
        response = self.session.post(
            f"{self.base_url}/",
            headers=headers,
            json=data,
            timeout=kwargs.get("timeout", 30)
        )
        response.raise_for_status()
        
        return response.json()
    
    def batch_extract(
        self,
        urls: List[str],
        response_format: str = "content",
        **kwargs
    ) -> List[Dict[str, Any]]:
        """
        Extraction par lot de plusieurs URLs
        
        Args:
            urls: Liste des URLs à extraire
            response_format: Format de réponse
            **kwargs: Options pour chaque extraction
            
        Returns:
            Liste des résultats d'extraction
        """
        results = []
        for url in urls:
            try:
                result = self.extract(url, response_format=response_format, **kwargs)
                results.append({"url": url, "success": True, "data": result})
            except Exception as e:
                results.append({"url": url, "success": False, "error": str(e)})
        return results


# Instance pré-configurée avec la clé API fournie
jina_client = JinaReaderClient("jina_ff51a0349674437c850ebecd57041f65RjrRBpiqVF5HTsX4dOFRaNysiA8g")


def extract_url(url: str, format: str = "content") -> str:
    """
    Fonction helper simple pour extraire une URL
    
    Args:
        url: URL à extraire
        format: content, markdown, html, text
        
    Returns:
        Contenu extrait
    """
    return jina_client.extract_simple(url, format)


def extract_full(url: str, **kwargs) -> Dict[str, Any]:
    """
    Fonction helper pour extraction complète avec toutes les options
    
    Args:
        url: URL à extraire
        **kwargs: Options d'extraction
        
    Returns:
        Résultat complet de l'extraction
    """
    return jina_client.extract(url, **kwargs)


if __name__ == "__main__":
    # Test rapide
    test_url = "https://example.com"
    try:
        result = extract_url(test_url, "content")
        print(f"Extraction réussie de {test_url}")
        print(f"Contenu (200 premiers caractères): {result[:200]}...")
    except Exception as e:
        print(f"Erreur: {e}")
