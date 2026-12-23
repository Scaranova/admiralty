"""The command line, see docs/cli.md. It prints; the other modules compute."""

import argparse
import sys

from . import StockroomError, audit, importer, inventory, money, orders, reports, search
from .models import Product
from .store import Store


def _line(text: str) -> tuple[str, int]:
    sku, _, quantity = text.rpartition(":")
    if not sku or not quantity.isdigit():
        raise argparse.ArgumentTypeError(f"{text!r}: SKU:QUANTITY expected")
    return sku, int(quantity)


def product_add(store, args):
    if args.sku in store.products:
        raise StockroomError(f"{args.sku} exists already")
    tags = [tag for tag in args.tags.split(",") if tag]
    store.products[args.sku] = Product(args.sku, args.name, money.parse(args.price), tags, args.threshold)
    print(f"added {args.sku}")


def product_list(store, args):
    for product in store.products.values():
        print(f"{product.sku}  {product.name}  {money.format(product.price)}")


def product_import(store, args):
    print(f"{importer.import_products(store, args.file, args.format)} products imported")


def product_export(store, args):
    print(f"{importer.export_products(store, args.file, args.format)} products exported")


def stock_receive(store, args):
    print(f"{args.sku}: {inventory.receive(store, args.sku, args.quantity)} on hand")


def stock_adjust(store, args):
    print(f"{args.sku}: {inventory.adjust(store, args.sku, args.difference, args.reason)} on hand")


def stock_level(store, args):
    level = store.level(args.sku)
    print(f"{args.sku}: {level.on_hand} on hand, {level.reserved} reserved, {level.available} available")


def order_create(store, args):
    order = orders.create(store, args.customer, args.lines, args.region)
    print(f"order {order.id}: {money.format(order.total)}")


def order_confirm(store, args):
    print(f"order {orders.confirm(store, args.id).id} confirmed")


def order_ship(store, args):
    print(f"order {orders.ship(store, args.id).id} shipped")


def order_cancel(store, args):
    order = orders.cancel(store, args.id)
    print(f"order {order.id} cancelled, fee {money.format(order.fee)}")


def order_show(store, args):
    order = store.order(args.id)
    print(f"order: {order.id}")
    print(f"customer: {order.customer}")
    print(f"status: {order.status}")
    print(f"region: {order.region}")
    for line in order.lines:
        print(f"line: {line.sku} x {line.quantity} at {money.format(line.unit_price)}")
    print(f"subtotal: {money.format(order.subtotal)}")
    print(f"discount: {money.format(order.discount)}")
    print(f"tax: {money.format(order.tax)}")
    print(f"total: {money.format(order.total)}")


def report_low_stock(store, args):
    for sku, available, limit in reports.low_stock(store):
        print(f"{sku}  available {available}, threshold {limit}")


def report_value(store, args):
    print(money.format(reports.stock_value(store)))


def report_sales(store, args):
    for month, count, total in reports.sales_by_month(store):
        print(f"{month}  {count} orders  {money.format(total)}")


def report_top(store, args):
    for sku, quantity in reports.top_products(store, args.limit):
        print(f"{sku}  {quantity}")


def run_search(store, args):
    for product in search.search(store, " ".join(args.words)):
        print(f"{product.sku}  {product.name}")


def show_log(store, args):
    for event in audit.tail(store, args.last):
        print(audit.line(event))


def parser() -> argparse.ArgumentParser:
    top = argparse.ArgumentParser(prog="stockroom")
    top.add_argument("--db", default="stockroom.json", help="data file")
    commands = top.add_subparsers(required=True, metavar="COMMAND")

    def group(name):
        return commands.add_parser(name).add_subparsers(required=True, metavar="ACTION")

    def action(where, name, run, *arguments):
        sub = where.add_parser(name)
        for flags, options in arguments:
            sub.add_argument(*flags, **options)
        sub.set_defaults(run=run)

    def arg(*flags, **options):
        return flags, options

    product = group("product")
    action(product, "add", product_add, arg("sku"), arg("name"), arg("price"), arg("--tags", default=""),
           arg("--threshold", type=int))
    action(product, "list", product_list)
    action(product, "import", product_import, arg("file"), arg("--format"))
    action(product, "export", product_export, arg("file"), arg("--format"))

    stock = group("stock")
    action(stock, "receive", stock_receive, arg("sku"), arg("quantity", type=int))
    action(stock, "adjust", stock_adjust, arg("sku"), arg("difference", type=int), arg("reason"))
    action(stock, "level", stock_level, arg("sku"))

    order = group("order")
    action(order, "create", order_create, arg("customer"), arg("lines", nargs="+", type=_line, metavar="SKU:N"),
           arg("--region"))
    for name, run in (("confirm", order_confirm), ("ship", order_ship), ("cancel", order_cancel), ("show", order_show)):
        action(order, name, run, arg("id", type=int))

    report = group("report")
    action(report, "low-stock", report_low_stock)
    action(report, "value", report_value)
    action(report, "sales", report_sales)
    action(report, "top", report_top, arg("--limit", type=int, default=5))

    action(commands, "search", run_search, arg("words", nargs="+"))
    action(commands, "log", show_log, arg("--last", type=int))
    return top


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    try:
        store = Store(args.db)
        args.run(store, args)
        store.save()
    except StockroomError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0
