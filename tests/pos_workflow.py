"""xvfb-run -n 195 -s '-screen 0 1366x768x24 -nolisten tcp' python3 tests/pos_workflow.py.

Use a dedicated display when other GUI regressions run concurrently.
Runs demo only; checkout is intentionally disabled. Requires the table redraw
tools and zbarimg. Saving, print choice, and retry use the headless Rust tests.
"""
import ctypes
import subprocess
import time
from pathlib import Path

import table_redraw as ui
from table_redraw import ROOT, x11, xtest, display, click, capture, pixels, page_position, page_click, row_click, PAGE_WIDTH


def navigate(name):
    """Visible history labels retain their canonical routing names."""
    name = {"Riwayat pembayaran": "Pembayaran", "Riwayat retur": "Retur"}.get(name, name)
    ui.navigate(name)

x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
x11.XStringToKeysym.restype = ctypes.c_ulong
x11.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
xtest.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
                          ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)), ctypes.POINTER(ctypes.c_uint)]
x11.XFetchName.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_char_p)]
x11.XFree.argtypes = [ctypes.c_void_p]
x11.XGetGeometry.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
    ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_uint),
    ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint)]
x11.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]


def key(name):
    name = {"-": "minus", ".": "period", ",": "comma"}.get(name, name)
    code = x11.XKeysymToKeycode(display, x11.XStringToKeysym(name.encode()))
    assert code, name
    xtest.XTestFakeKeyEvent(display, code, 1, 0)
    x11.XFlush(display)
    time.sleep(0.04)
    xtest.XTestFakeKeyEvent(display, code, 0, 0)
    x11.XFlush(display)
    time.sleep(0.04)


def chord(modifier, name):
    code = x11.XKeysymToKeycode(display, x11.XStringToKeysym(modifier.encode()))
    assert code, modifier
    xtest.XTestFakeKeyEvent(display, code, 1, 0)
    x11.XFlush(display)
    try:
        key(name)
    finally:
        xtest.XTestFakeKeyEvent(display, code, 0, 0)
        x11.XFlush(display)


def scan(code):
    for char in code:
        key(char)
    key("Return")
    time.sleep(0.25)


def type_text(text):
    for char in text:
        key(char)


def replace_field(title, x, y, text):
    window_click(title, x, y)
    chord("Control_L", "a")
    type_text(text)


def replace_page_field(x, y, text):
    page_click(x, y)
    chord("Control_L", "a")
    type_text(text)


def windows():
    root, parent, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint()
    children = ctypes.POINTER(ctypes.c_ulong)()
    x11.XQueryTree(display, x11.XDefaultRootWindow(display), ctypes.byref(root),
                   ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count))
    result = {}
    for i in range(count.value):
        name = ctypes.c_char_p()
        if x11.XFetchName(display, children[i], ctypes.byref(name)) and name.value:
            result[name.value.decode()] = children[i]
        if name:
            x11.XFree(name)
    if children:
        x11.XFree(children)
    return result


def window_geometry(title):
    root = ctypes.c_ulong()
    x, y = ctypes.c_int(), ctypes.c_int()
    width, height, border, depth = [ctypes.c_uint() for _ in range(4)]
    x11.XGetGeometry(display, windows()[title], ctypes.byref(root), ctypes.byref(x), ctypes.byref(y),
        ctypes.byref(width), ctypes.byref(height), ctypes.byref(border), ctypes.byref(depth))
    return x.value, y.value, width.value, height.value


def window_click(title, px, py, button=1):
    x, y, width, _ = window_geometry(title)
    click(x + (width + px if px < 0 else px), y + py, button=button)


def focus_window(title):
    x11.XSetInputFocus(display, windows()[title], 1, 0)
    x11.XFlush(display)
    time.sleep(0.1)


def window_pixels(image, title, px, py, width, height):
    x, y, _, _ = window_geometry(title)
    return pixels(image, f"{width}x{height}+{x + px}+{y + py}")


def decode_preview(name):
    screenshot(name)
    decoded = subprocess.run(["zbarimg", "--quiet", "--raw", "--nodbus", "-Sdisable", "-Scode128.enable", f"/tmp/apotek-pos-{name}.png"], text=True, capture_output=True)
    assert decoded.returncode in (0, 4), decoded.stderr
    return set(decoded.stdout.splitlines())


def screenshot(name):
    path = Path(f"/tmp/apotek-pos-{name}.png")
    image = capture()
    path.write_bytes(image)
    return image


def cart_region(x, width, row=0, height=24):
    px, py = page_position(x, 268)
    return f"{width * PAGE_WIDTH // 1200}x{height}+{px}+{py + 36 + row * 32 + 4}"


def purchase_region(x, width, row=0, height=24):
    px, py = page_position(x, 234)
    return f"{width * PAGE_WIDTH // 1200}x{height}+{px}+{py + 36 + row * 32 + 4}"


def report_region(x, y, width, height):
    px, py = page_position(x, y)
    return f"{width * PAGE_WIDTH // 1200}x{height}+{px}+{py}"


def master_ed_region():
    px, py = page_position(1035,166)
    return f"{100 * PAGE_WIDTH // 1200}x24+{px}+{py + 40}"


import os
import tempfile
from urllib.parse import unquote, urlparse

with tempfile.TemporaryDirectory(prefix="apotek-pos-test-") as directory:
    folder=Path(directory);uri_file=folder/"opened-uri";opener=folder/"xdg-open"
    opener.write_text('#!/usr/bin/python3\nimport os,sys\nfrom pathlib import Path\nPath(os.environ["APOTEK_OPEN_URI_FILE"]).write_text(sys.argv[1])\n')
    opener.chmod(0o755);env=os.environ.copy();env["PATH"]=directory+os.pathsep+env["PATH"];env["APOTEK_OPEN_URI_FILE"]=str(uri_file)
    app=subprocess.Popen([str(ROOT/"target/debug/kasir_apotek"),"--preview"],cwd=ROOT,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    def document():
        time.sleep(0.3)
        assert uri_file.exists(), "Preview did not open a document"
        text = Path(unquote(urlparse(uri_file.read_text()).path)).read_text()
        uri_file.unlink()
        return text

    def printed_report(receipt_menu=True):
        uri_file.unlink(missing_ok=True)
        page_click(872, 41)
        for _ in range(2 if receipt_menu else 1):
            key("Down")
        key("Return")
        return document()
    try:
        time.sleep(0.8)
        navigate("Pembelian");page_click(1080,41);key("F8");time.sleep(0.15)
        purchase_before=screenshot("purchase-cart-before-edit")
        assert len(set(pixels(purchase_before,purchase_region(636,92))))>2,"Purchase batch missing from cart"
        assert len(set(pixels(purchase_before,purchase_region(736,96))))>2,"Purchase ED missing from cart"
        key("F4");time.sleep(0.2)
        purchase_editor="Edit barang pembelian"
        assert purchase_editor in windows(),"F4 did not open purchase item editing"
        replace_field(purchase_editor,70,138,"3")
        replace_field(purchase_editor,216,138,"1234")
        replace_field(purchase_editor,100,220,"gui-batch")
        replace_field(purchase_editor,450,220,"2030-12-31")
        key("F3");time.sleep(0.2)
        assert purchase_editor not in windows(),"Purchase item did not save through F3"
        purchase_after=screenshot("purchase-cart-edited")
        for x,width in [(284,32),(636,92),(736,96)]:
            assert pixels(purchase_after,purchase_region(x,width))!=pixels(purchase_before,purchase_region(x,width)),"Purchase quantity/batch/ED edit was lost"
        key("Return");time.sleep(0.15)
        assert purchase_editor in windows(),"Enter on purchase cart did not open editing"
        replace_field(purchase_editor,70,138,"4");key("Escape");time.sleep(0.15)
        assert pixels(screenshot("purchase-edit-cancelled"),purchase_region(284,32))==pixels(purchase_after,purchase_region(284,32)),"Cancelled purchase edit changed the cart"
        key("F1");time.sleep(0.25)
        assert "Tambah barang pembelian" in windows();screenshot("purchase-form");key("Escape");time.sleep(0.2)
        navigate("Piutang")
        all_dates=screenshot("receivables-all-dates")
        page_click(924,128)
        assert pixels(screenshot("receivables-date-filter-enabled"),report_region(28,112,144,34))!=pixels(all_dates,report_region(28,112,144,34)),"All-date checkbox did not enable invoice dates"
        replace_page_field(92,128,"3000-01-01");replace_page_field(252,128,"3000-12-31");key("F5")
        empty_debts=printed_report(False)
        assert "CTH-JL-" not in empty_debts,"Invoice date filter did not restrict receivables"
        page_click(924,128);key("F5")
        old_debts=printed_report(False)
        assert "Seluruh tagihan belum lunas" in old_debts and "CTH-JL-004" in old_debts,"All-date receivables still depended on disabled invoice dates"
        navigate("Riwayat pembayaran");screenshot("payment-history-label")
        page_click(896,569);time.sleep(0.2)
        assert "Lihat faktur" in windows(),"Payment history did not expose the focused invoice"
        key("Escape");time.sleep(0.15)
        replace_page_field(550,128,"PEMBELIAN");key("Return")
        payment_history=printed_report(False)
        assert "Riwayat pembayaran" in payment_history and "PEMBELIAN" in payment_history and "PENJUALAN" not in payment_history,"Mixed payment history search or canonical navigation failed"
        navigate("Riwayat retur");screenshot("return-history-label")
        return_history=printed_report(False)
        assert "Seluruh riwayat retur" in return_history and "Sisa refund (Rp)" in return_history,"Return history lost old dates or deferred refund column"
        navigate("Penjualan");replace_page_field(550,128,"CTH-JL-004");key("Return")
        searched_sales=printed_report()
        assert "CTH-JL-004" in searched_sales and "CTH-JL-003" not in searched_sales and "1 hasil" in searched_sales,"Printed report did not preserve the matched search/count"
        replace_page_field(550,128,"");key("Return")
        print("PASS: purchase Batch/ED/F4 and finance filters/history/invoice/print",flush=True)
        navigate("Penjualan")
        report_before=screenshot("report-single-page")
        page_click(750,569);page_click(466,569)
        assert pixels(screenshot("report-disabled-paging"),report_region(536,552,164,34))==pixels(report_before,report_region(536,552,164,34)),"Single-page report accepted invalid page navigation"
        page_click(550,128);type_text("CTH-JL-004");key("Return")
        report_searched=screenshot("report-query-search")
        assert pixels(report_searched,report_region(28,166,600,164))!=pixels(report_before,report_region(28,166,600,164)),"Report search did not change matched rows"
        page_click(550,128);chord("Control_L","a");key("BackSpace");key("Return")
        hx,hy=page_position(28,20);sales_heading_region=f"{900 * PAGE_WIDTH // 1200}x32+{hx}+{hy}"
        sales_heading=pixels(screenshot("sales-list-before-cashier"),sales_heading_region)
        key("F1");time.sleep(0.2)
        key("F5");key("Return");key("F1");time.sleep(0.2)
        assert "Tambah barang pembelian" not in windows(),"Hidden purchase intercepted F1"
        assert "Tambah obat penjualan" in windows(),"Cashier F1 did not open master medicines"
        picker="Tambah obat penjualan"
        initial_picker=screenshot("sale-medicine-picker")
        key("Down");down_picker=screenshot("picker-arrow-from-search")
        assert window_pixels(down_picker,picker,24,136,650,160)!=window_pixels(initial_picker,picker,24,136,650,160),"Arrow from initial search did not select a medicine"
        key("Up");up_picker=screenshot("picker-arrow-up")
        assert window_pixels(up_picker,picker,24,136,650,160)!=window_pixels(down_picker,picker,24,136,650,160),"Arrow Up did not change medicine selection"
        key("Return");key("3");quantity_picker=screenshot("picker-enter-from-list")
        assert window_pixels(quantity_picker,picker,24,336,100,34)!=window_pixels(up_picker,picker,24,336,100,34),"Enter from list did not focus quantity"
        key("Escape");time.sleep(0.2)
        assert "Tambah obat penjualan" not in windows(),"Escape did not close medicine picker"
        key("F1");time.sleep(0.2);empty_search=screenshot("picker-empty-search")
        key("Return");key("3");empty_enter=screenshot("picker-empty-enter")
        assert window_pixels(empty_enter,picker,24,336,100,34)!=window_pixels(empty_search,picker,24,336,100,34),"Enter on unchanged empty search did not focus quantity"
        key("Escape");time.sleep(0.2)
        scan("cth-001");first=screenshot("first-scan");assert "Tambah obat penjualan" not in windows()
        code=pixels(first,cart_region(40,96));assert len(set(code))>1,"Scan did not add medicine"
        key("F10");key("F10")
        scan("cth-001");second=screenshot("second-scan");assert pixels(second,cart_region(40,96))==code
        assert pixels(first,cart_region(604,24))!=pixels(second,cart_region(604,24)),"Scan did not increase quantity"
        assert len(set(pixels(second,cart_region(40,740,row=1))))==1,"Repeated scan did not merge"
        key("F8");key("F4");time.sleep(0.15)
        chord("Control_L","a");key("1");key("Return");time.sleep(0.15)
        edited=screenshot("cart-quantity-keyboard")
        assert pixels(edited,cart_region(604,24))!=pixels(second,cart_region(604,24)),"F4 did not edit cart quantity"
        key("Return");time.sleep(0.15);chord("Control_L","a");key("2");key("Return");time.sleep(0.15)
        # Restore scanner focus before the next scan.
        page_click(80,235)
        second=screenshot("cart-quantity-restored")
        scan("0000000000000000");unknown=screenshot("unknown-scan");assert pixels(unknown,cart_region(40,780,height=160))==pixels(second,cart_region(40,780,height=160))
        key("F1");time.sleep(0.2);scan("paracetamol")
        assert "Tambah obat penjualan" in windows(),"Manual medicine picker disappeared"
        key("Down");key("Up");key("Return");key("3")
        before_unit=window_pixels(screenshot("picker-master-unit"),picker,144,336,180,34)
        key("Tab");key("Down")
        assert window_pixels(screenshot("picker-unit-locked"),picker,144,336,180,34)==before_unit,"Keyboard changed the locked master unit"
        key("Return");time.sleep(0.2)
        assert "Tambah obat penjualan" not in windows(),"Keyboard medicine selection did not add to cart"
        manual=screenshot("keyboard-added")
        assert pixels(manual,cart_region(604,24))!=pixels(second,cart_region(604,24)),"Keyboard quantity did not apply"
        scan("cth-001");resumed=screenshot("scan-after-picker")
        assert pixels(resumed,cart_region(604,24))!=pixels(manual,cart_region(604,24)),"Picker did not return focus to scanner"
        page_click(75,509);key("BackSpace");key("1");key("0");page_click(384,509);key("BackSpace");key("5");key("0");key("0")
        key("F2")
        for char in "5000":key(char)
        first_payment=screenshot("invoice-discount")
        key("F2")
        for char in "5000":key(char)
        payment=screenshot("keyboard-payment")
        px,py=page_position(886,498)
        payment_region=f"{180 * PAGE_WIDTH // 1200}x22+{px}+{py}"
        assert pixels(payment,payment_region)==pixels(first_payment,payment_region),"F2 did not replace the payment value"
        key("F2")
        for char in "110000":key(char)
        grouped_payment=screenshot("accounting-payment")
        key("F2")
        for char in "110.000":key(char)
        assert pixels(screenshot("accounting-payment-with-separator"),payment_region)==pixels(grouped_payment,payment_region),"Accounting separator changed the payment"
        key("Home")
        for _ in range(4):key("Right")
        key("BackSpace");key("End");deleted_payment=screenshot("accounting-payment-delete")
        key("F2")
        for char in "11000":key(char)
        assert pixels(screenshot("accounting-payment-after-delete"),payment_region)==pixels(deleted_payment,payment_region),"Backspace beside the thousands separator did not remove a digit"
        print("PASS: sales picker/scans/cart/F2 and accounting separator editing",flush=True)
        before_save=set(windows());key("Return");key("F3");time.sleep(0.2)
        assert set(windows())==before_save,"Demo checkout opened a print dialog"
        assert pixels(screenshot("demo-checkout-disabled"),cart_region(40,780,height=160))==pixels(payment,cart_region(40,780,height=160)),"Demo checkout changed the cart"
        assert not uri_file.exists(),"Cashier unexpectedly opened the browser"
        key("Escape");time.sleep(0.2)
        assert app.poll() is None,"Cashier Escape closed the application"
        assert pixels(screenshot("cashier-escape-history"),sales_heading_region)==sales_heading,"Cashier Escape did not return to sales history"
        key("Escape");time.sleep(0.2)
        assert app.poll() is None,"Escape on history closed the application"
        key("F1");time.sleep(0.2)
        assert pixels(screenshot("cashier-draft-after-escape"),cart_region(40,780,height=160))==pixels(payment,cart_region(40,780,height=160)),"Escape discarded the unsaved cart"
        navigate("Obat");master=screenshot("master");assert len(set(pixels(master,master_ed_region())))>1,"ED missing"
        key("Home")
        shift=x11.XKeysymToKeycode(display,x11.XStringToKeysym(b"Shift_L"));xtest.XTestFakeKeyEvent(display,shift,1,0);x11.XFlush(display)
        for _ in range(4): key("Down")
        xtest.XTestFakeKeyEvent(display,shift,0,0);x11.XFlush(display)
        chord("Shift_L","F10");screenshot("context");key("Down");key("Down");key("Down");key("Return");time.sleep(0.25)
        assert "Cetak barcode" in windows(),"Barcode menu did not open";screenshot("barcode-queue")
        window_click("Cetak barcode",300,190)
        before_append = screenshot("barcode-before-append")
        before_add = window_pixels(screenshot("barcode-before-add"),"Cetak barcode",24,490,500,20)
        window_click("Cetak barcode",840,35);time.sleep(0.25)
        assert "Pilih banyak obat" in windows(),"Tambah obat failed to open the picker"
        window_click("Pilih banyak obat",150,105);scan("cth-016")
        window_click("Pilih banyak obat",150,154)
        window_click("Pilih banyak obat",650,455);time.sleep(0.2)
        assert "Pilih banyak obat" not in windows(),"Chosen medicine did not enter the queue"
        assert window_pixels(screenshot("barcode-after-add"),"Cetak barcode",24,490,500,20) != before_add,"Tambah obat did not update label queue"
        xtest.XTestFakeKeyEvent(display,shift,1,0);x11.XFlush(display);window_click("Cetak barcode",300,222);xtest.XTestFakeKeyEvent(display,shift,0,0);x11.XFlush(display)
        assert window_pixels(screenshot("barcode-append-selection"),"Cetak barcode",600,147,40,24) == window_pixels(before_append,"Cetak barcode",600,147,40,24),"Adding medicine moved Shift anchor to first row"
        window_click("Cetak barcode",874,461);time.sleep(0.25)
        assert "Pratinjau lembar barcode" in windows(),"Mass barcode sheet preview did not open"
        expected = {f"CTH-{i:03}" for i in range(1,6)} | {"CTH-016"}
        assert expected <= decode_preview("barcode-sheet"),"Medicine barcodes missing from native sheet"
        window_click("Pratinjau lembar barcode",-90,35);key("Down");key("Return");time.sleep(0.2)
        zoomed = decode_preview("barcode-sheet-zoom-left")
        window_click("Pratinjau lembar barcode",-90,window_geometry("Pratinjau lembar barcode")[3]-100)
        zoomed |= decode_preview("barcode-sheet-zoom-right")
        assert expected <= zoomed,"Zoom or horizontal panning lost barcodes from native sheet"
        print("PASS: six selected barcodes at150% and200% with horizontal panning",flush=True)
        assert not uri_file.exists(),"Barcode preview unexpectedly opened the browser"
        before_dialog = set(windows())
        window_click("Pratinjau lembar barcode",-114,window_geometry("Pratinjau lembar barcode")[3]-31);time.sleep(0.3)
        screenshot("native-printer-result")
        new_dialogs = set(windows()) - before_dialog
        assert new_dialogs,"Native print dialog did not open"
        printer_dialog = "Print" if "Print" in new_dialogs else sorted(new_dialogs)[0]
        focus_window(printer_dialog)
        key("Escape");time.sleep(0.2)
        assert printer_dialog not in windows(),"Escape did not cancel native printing"
        assert not uri_file.exists(),"Barcode print unexpectedly opened the browser"
        key("Escape");time.sleep(0.2)
        before_qty = screenshot("barcode-before-quantity")
        window_click("Cetak barcode",300,158);xtest.XTestFakeKeyEvent(display,shift,1,0);x11.XFlush(display);window_click("Cetak barcode",300,190);xtest.XTestFakeKeyEvent(display,shift,0,0);x11.XFlush(display)
        window_click("Cetak barcode",742,269);key("BackSpace");key("2");window_click("Cetak barcode",830,315)
        after_qty = screenshot("barcode-after-quantity")
        assert window_pixels(before_qty,"Cetak barcode",600,147,40,24) != window_pixels(after_qty,"Cetak barcode",600,147,40,24),"Quantity did not change in label queue"
        window_click("Cetak barcode",300,158)
        control=x11.XKeysymToKeycode(display,x11.XStringToKeysym(b"Control_L"))
        key("Home");chord("Control_L","Down");chord("Control_L","Down");chord("Control_L","space")
        before_ctrl=screenshot("barcode-before-ctrl-quantity")
        window_click("Cetak barcode",742,269);key("BackSpace");key("3");window_click("Cetak barcode",830,315)
        after_ctrl=screenshot("barcode-after-ctrl-quantity")
        for y in [147,211]:
            assert window_pixels(before_ctrl,"Cetak barcode",600,y,40,24) != window_pixels(after_ctrl,"Cetak barcode",600,y,40,24),"Ctrl-selected quantity did not change"
        assert window_pixels(before_ctrl,"Cetak barcode",600,179,40,24) == window_pixels(after_ctrl,"Cetak barcode",600,179,40,24),"Ctrl changed an unselected row"
        window_click("Cetak barcode",300,190)
        xtest.XTestFakeKeyEvent(display,shift,1,0);x11.XFlush(display);window_click("Cetak barcode",300,190);xtest.XTestFakeKeyEvent(display,shift,0,0);x11.XFlush(display)
        before_single=screenshot("barcode-before-single-shift")
        window_click("Cetak barcode",742,269);key("BackSpace");key("4");window_click("Cetak barcode",830,315)
        after_single=screenshot("barcode-after-single-shift")
        for y in [147,211]:
            assert window_pixels(before_single,"Cetak barcode",600,y,40,24) == window_pixels(after_single,"Cetak barcode",600,y,40,24),"Shift-click on same row selected extra medicines"
        assert window_pixels(before_single,"Cetak barcode",600,179,40,24) != window_pixels(after_single,"Cetak barcode",600,179,40,24),"Single selected quantity did not change"
        window_click("Cetak barcode",874,461);time.sleep(0.2)
        decoded = decode_preview("barcode-quantity-sheet")
        for _ in range(24):window_click("Pratinjau lembar barcode",400,300,button=5)
        decoded |= decode_preview("barcode-quantity-sheet-bottom")
        assert expected <= decoded,"Quantity change lost medicines from sheet"
        key("Escape");time.sleep(0.2)
        window_click("Cetak barcode",106,461);time.sleep(0.2)
        window_click("Cetak barcode",840,35);time.sleep(0.25)
        assert "Pilih banyak obat" in windows(),"Multiple-medicine picker did not open"
        window_click("Pilih banyak obat",90,455)
        window_click("Pilih banyak obat",650,455);time.sleep(0.2)
        all_status = window_pixels(screenshot("barcode-all"),"Cetak barcode",24,490,500,20)
        window_click("Cetak barcode",840,35);time.sleep(0.2)
        window_click("Pilih banyak obat",90,455);window_click("Pilih banyak obat",650,455);time.sleep(0.2)
        assert window_pixels(screenshot("barcode-all-repeat"),"Cetak barcode",24,490,500,20) == all_status,"Picking the same medicines duplicated labels"
        assert not uri_file.exists(),"Barcode queue unexpectedly opened browser"
        key("Escape");time.sleep(0.2);row_click(4,button=3);key("Down");key("Down");key("Return");time.sleep(0.25)
        assert "Kartu stok obat" in windows();screenshot("stock-card");key("Escape");time.sleep(0.2)
        row_click(4,button=3)
        for _ in range(4):key("Down")
        key("Return");time.sleep(0.25);assert "Rincian per penerimaan" in windows();screenshot("batch-ed");key("Escape")
        navigate("Penjualan");screenshot("history");page_click(872,41);key("Down");key("Return");time.sleep(0.25)
        assert "Pratinjau struk" in windows(),"Archived receipt missing from app"
        assert not uri_file.exists(),"Archived receipt unexpectedly opened browser"
        screenshot("archived-receipt");key("Escape");time.sleep(0.2)
        navigate("Rekap kas");key("Down");cash_focus=screenshot("cash-recap-demo")
        cx,cy=page_position(28,174)
        # Exclude the outer antialiased frame; compare contents and focused row.
        cash_region=f"{450 * PAGE_WIDTH // 1200 - 8}x252+{cx+4}+{cy+4}"
        key("Left");key("Up");key("Down");key("Right")
        assert pixels(screenshot("cash-sidebar-return"),cash_region)==pixels(cash_focus,cash_region),"Sidebar did not restore cash table selection/focus"
        key("Left");key("Home");key("Down");key("Right");key("Return");time.sleep(0.25)
        assert pixels(screenshot("cash-sidebar-sales"),sales_heading_region)==sales_heading,"Keyboard sidebar did not open sales history"
        key("Left")
        for _ in range(6):key("Down")
        key("Return");time.sleep(0.25)
        assert pixels(screenshot("sales-sidebar-cash"),cash_region)==pixels(cash_focus,cash_region),"Sales table did not return to cash through sidebar"

        before_cash=set(windows());key("F2");key("F3");key("F4");time.sleep(0.2)
        assert set(windows())==before_cash,"Demo cash recording opened a writable dialog"
        navigate("Pengaturan");page_click(1100,41);time.sleep(0.25)
        import table_redraw as ui
        ui.expanded=2
        x,y=page_position(40,20)
        active=f"2x2+32+{ui.nav_rows()['Operator']}"
        assert pixels(screenshot("settings-accounts"),active)==bytes.fromhex('e7f3f1')*4,"Settings did not open employee accounts"
        navigate("Pengaturan");page_click(620,350)
        control=x11.XKeysymToKeycode(display,x11.XStringToKeysym(b"Control_L"))
        xtest.XTestFakeKeyEvent(display,control,1,0);x11.XFlush(display);key("a");xtest.XTestFakeKeyEvent(display,control,0,0);x11.XFlush(display)
        scan("baris pertama");scan("baris kedua")
        notes=screenshot("settings-multiline-footer")
        fx,fy=page_position(584,332)
        for offset in [6,23]:
            assert len(set(pixels(notes,f"140x12+{fx+10}+{fy+offset}")))>1,"Footer did not show ordinary multiline text"
        navigate("Penjualan")
        page_click(924,128);screenshot("history-filters")
        page_click(960,195);key("Down");key("Down");key("Return")
        page_click(872,41);key("Down");key("Down");key("Return");listed=document()
        assert "<th>Dokter</th>" not in listed, "Doctor is still shown in printed sales"
        assert "KREDIT" in listed and "TUNAI" not in listed, "Additional payment filter did not apply"
        navigate("Laporan");page_click(872,41);key("Down");key("Return");key("Return");time.sleep(0.3);chart=document();assert "Omzet" in chart and "Laba" in chart and "<svg" in chart
        assert app.poll() is None,"App crashed";print("PASS: purchase batch/ED and keyboard editing; report search, date filters, paging guards, invoice/history routes; sales/scans/demo checkout; barcode labels and native previews")
    finally:
        app.terminate();app.wait(timeout=5)
