import os

from checklib import Cli, library

StockroomError, formats, Product = library()

BOLT = Product("BOLT-8", "Bolt 8 mm", 35, ["hardware", "metal"], 20)
PLAIN = Product("X_1", "Plain", 0)
NASTY = Product("N-1", "a | b \\ c\\t + ? ' \" <&> ; # = : é [x], d", 123456, ["t-1"], 0)
LONG = Product("L-1", "word " * 40 + "end", 1, [], None)


class Formats(Cli):
    def same(self, name, text, products):
        self.assertEqual(formats.FORMATS[name].dumps(products), text)
        self.assertEqual(formats.FORMATS[name].loads(text), products)

    def round_trip(self, name, *products):
        module = formats.FORMATS[name]
        self.assertEqual(module.loads(module.dumps(list(products))), list(products))

    def bad(self, name, line, text):
        with self.subTest(text=text), self.assertRaisesRegex(StockroomError, f"^line {line}: "):
            formats.FORMATS[name].loads(text)

    def test_tsv(self):
        head = "sku\tname\tprice\ttags\tthreshold\n"
        self.same("tsv", head + "BOLT-8\tBolt 8 mm\t0.35\thardware|metal\t20\nX_1\tPlain\t0.00\t\t\n", [BOLT, PLAIN])
        self.round_trip("tsv", NASTY, LONG)
        self.assertIn("a | b \\\\ c\\\\t", formats.FORMATS["tsv"].dumps([NASTY]))
        self.bad("tsv", 1, "")
        self.bad("tsv", 3, head + "A\tB\t1.00\t\t\nA\tB\n")
        self.bad("tsv", 2, head + "A\tB\\x\t1.00\t\t\n")
        self.bad("tsv", 2, head + "A\tB\tx\t\t\n")

    def test_jsonl(self):
        self.same("jsonl", '{"sku": "BOLT-8", "name": "Bolt 8 mm", "price": 35, "tags": ["hardware", "metal"], "threshold": 20}\n'
                           '{"sku": "X_1", "name": "Plain", "price": 0, "tags": []}\n', [BOLT, PLAIN])
        self.round_trip("jsonl", NASTY, LONG)
        self.assertIn("é", formats.FORMATS["jsonl"].dumps([NASTY]))
        self.assertEqual(formats.FORMATS["jsonl"].loads("\n"), [])
        good = '{"sku": "A", "name": "B", "price": 1}'
        self.assertEqual(formats.FORMATS["jsonl"].loads(good), [Product("A", "B", 1)])
        for wrong in ['{"sku": "A", "name": "B"}', '{"sku": "A", "name": "B", "price": true}', '{"sku": "A", "name": "B", "price": "1"}',
                      '{"sku": "A", "name": "B", "price": 1, "color": "red"}', "{", "[]"]:
            self.bad("jsonl", 3, good + "\n\n" + wrong + "\n")

    def test_ini(self):
        self.same("ini", "[BOLT-8]\nname = Bolt 8 mm\nprice = 0.35\ntags = hardware, metal\nthreshold = 20\n\n"
                         "[X_1]\nname = Plain\nprice = 0.00\n", [BOLT, PLAIN])
        self.round_trip("ini", NASTY, LONG)
        self.assertEqual(formats.FORMATS["ini"].loads("; c\n[A]\nprice=1\n# c\nname =  x = y\n"), [Product("A", "x = y", 100)])
        self.assertEqual(formats.FORMATS["ini"].loads("\n"), [])
        self.bad("ini", 1, "name = x\n")
        self.bad("ini", 2, "[A]\ncolor = red\nname = x\nprice = 1\n")
        self.bad("ini", 4, "[A]\nname = x\nprice = 1\nname = y\n")
        self.bad("ini", 5, "[A]\nname = x\nprice = 1\n\n[A]\nname = x\nprice = 1\n")
        self.bad("ini", 2, "\n[A]\nname = x\n")

    def test_xml(self):
        head = '<?xml version="1.0" encoding="utf-8"?>\n'
        self.same("xml", head + '<products>\n  <product sku="BOLT-8" price="0.35" threshold="20">\n    <name>Bolt 8 mm</name>\n'
                  "    <tag>hardware</tag>\n    <tag>metal</tag>\n  </product>\n"
                  '  <product sku="X_1" price="0.00">\n    <name>Plain</name>\n  </product>\n</products>\n', [BOLT, PLAIN])
        self.same("xml", head + "<products>\n</products>\n", [])
        self.round_trip("xml", NASTY, LONG)
        self.bad("xml", 1, "")
        self.bad("xml", 3, head + "<products>\n<product></oops>\n</products>\n")
        self.bad("xml", 1, head + "<things>\n</things>\n")
        self.bad("xml", 1, head + '<products><product price="1"><name>x</name></product></products>\n')

    def test_fixed(self):
        self.same("fixed", "BOLT-8".ljust(16) + "Bolt 8 mm".ljust(40) + "0000000035" + "000020" + "hardware metal\n"
                  + "X_1".ljust(16) + "Plain".ljust(40) + "0000000000" + " " * 6 + "\n", [BOLT, PLAIN])
        for product in (Product("S" * 17, "x", 1), Product("S", "x" * 41, 1), Product("S", "x", 10**10), Product("S", "x", 1, [], 10**6),
                        Product("S", "x", 1, ["a b"])):
            with self.assertRaisesRegex(StockroomError, product.sku):
                formats.FORMATS["fixed"].dumps([product])
        self.bad("fixed", 2, "\nshort\n")
        self.bad("fixed", 1, "A".ljust(16) + "B".ljust(40) + "00000000x5" + " " * 6 + "\n")
        self.assertEqual(formats.FORMATS["fixed"].loads("\n"), [])

    def test_markdown(self):
        head = "| SKU | Name | Price | Tags | Threshold |\n|---|---|---:|---|---:|\n"
        self.same("markdown", head + "| BOLT-8 | Bolt 8 mm | 0.35 | hardware, metal | 20 |\n| X_1 | Plain | 0.00 | | |\n", [BOLT, PLAIN])
        self.same("markdown", head, [])
        self.round_trip("markdown", NASTY, LONG)
        self.assertEqual(formats.FORMATS["markdown"].loads("# T\n\n" + head + "| X_1 | Plain | 0.00 | | |\n\nEnd\n| a |\n"), [PLAIN])
        self.assertEqual(formats.FORMATS["markdown"].loads("nothing\n"), [])
        self.bad("markdown", 2, "x\n| A | B |\n")
        self.bad("markdown", 2, head.split("\n")[0] + "\n|---|\n")
        self.bad("markdown", 3, head + "| A | B | 1.00 | |\n")

    def test_edi(self):
        self.same("edi", "HDR+PRODUCTS+2'\nPRD+BOLT-8+Bolt 8 mm+35'\nTAG+hardware'\nTAG+metal'\nMIN+20'\nPRD+X_1+Plain+0'\nEND+2'\n",
                  [BOLT, PLAIN])
        self.same("edi", "HDR+PRODUCTS+0'\nEND+0'\n", [])
        self.round_trip("edi", NASTY, LONG)
        self.assertIn("PRD+Q+a?+b??c?'d+1'", formats.FORMATS["edi"].dumps([Product("Q", "a+b?c'd", 1)]))
        self.bad("edi", 1, "")
        self.bad("edi", 1, "PRD+A+B+1'\nEND+1'\n")
        self.bad("edi", 1, "HDR+PRODUCTS+2'\nPRD+A+B+1'\nEND+1'\n")
        self.bad("edi", 3, "HDR+PRODUCTS+1'\nPRD+A+B+1'\nEND+2'\n")
        self.bad("edi", 2, "HDR+PRODUCTS+1'\nPRD+A+B+1'\n")
        self.bad("edi", 4, "HDR+PRODUCTS+1'\nPRD+A+B+1'\nEND+1'\nTAG+x'\n")
        self.bad("edi", 2, "HDR+PRODUCTS+1'\nTAG+x'\nPRD+A+B+1'\nEND+1'\n")
        self.bad("edi", 2, "HDR+PRODUCTS+1'\nPRD+A+B'\nEND+1'\n")
        self.bad("edi", 2, "HDR+PRODUCTS+1'\nPRD+A+B+1\nEND+1'\n")
        self.bad("edi", 3, "HDR+PRODUCTS+1'\nPRD+A+B+1'\nXYZ+1'\nEND+1'\n")

    def test_cards(self):
        self.same("cards", "SKU: BOLT-8\nName: Bolt 8 mm\nPrice: 0.35\nTag: hardware\nTag: metal\nThreshold: 20\n\n"
                           "SKU: X_1\nName: Plain\nPrice: 0.00\n", [BOLT, PLAIN])
        self.round_trip("cards", NASTY, LONG, BOLT)
        self.same("cards", "SKU: A\nName: " + "x" * 60 + "\n  " + "x" * 60 + "\n  y\nPrice: 0.01\n", [Product("A", "x" * 120 + "y", 1)])
        self.assertEqual(formats.FORMATS["cards"].loads("\n\nSKU: A\nPrice: 1\nName: B\n\n\n\nSKU: C\nName: D\nPrice: 1\n"),
                         [Product("A", "B", 100), Product("C", "D", 100)])
        self.bad("cards", 1, "Name: B\nSKU: A\nPrice: 1\n")
        self.bad("cards", 3, "SKU: A\nName: B\nColor: red\nPrice: 1\n")
        self.bad("cards", 3, "SKU: A\nName: B\nName: C\nPrice: 1\n")
        self.bad("cards", 1, "  x\nSKU: A\nName: B\nPrice: 1\n")
        self.bad("cards", 2, "\nSKU: A\nName: B\n")

    def test_import_and_export(self):
        self.cli("product", "add", "A", "Thing", "10.00", "--tags", "metal,small")
        for extension in ("tsv", "jsonl", "ini", "xml", "fix", "md", "edi", "cards"):
            path = os.path.join(self.folder, "p." + extension)
            self.assertEqual(self.cli("product", "export", path), "1 products exported\n")
            self.assertEqual(self.cli("product", "import", path), "1 products imported\n")
