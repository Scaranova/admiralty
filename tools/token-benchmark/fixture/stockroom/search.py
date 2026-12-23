"""Product search: every word must match the SKU, the name or a tag; the closest match comes first."""

import re
import unicodedata

from .models import Product


def words(text: str) -> list[str]:
    plain = unicodedata.normalize("NFKD", text.lower())
    plain = "".join(c for c in plain if not unicodedata.combining(c))
    return re.findall(r"[a-z0-9]+", plain)


def _score(word: str, product: Product) -> int:
    """0: no match. A whole word counts more than a prefix, the SKU more than the name, the name more than a tag."""
    best = 0
    for weight, field in ((4, product.sku), (3, product.name), (1, " ".join(product.tags))):
        for candidate in words(field):
            if candidate == word:
                best = max(best, weight * 2)
            elif candidate.startswith(word):
                best = max(best, weight)
    return best


def search(store, query: str) -> list[Product]:
    wanted = words(query)
    if not wanted:
        return []
    found = []
    for product in store.products.values():
        scores = [_score(word, product) for word in wanted]
        if all(scores):
            found.append((-sum(scores), product.sku, product))
    return [product for _, _, product in sorted(found, key=lambda row: row[:2])]
