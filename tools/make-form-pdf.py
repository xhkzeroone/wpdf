#!/usr/bin/env python3
"""Write a small PDF with an AcroForm, to try wpdf's form filling by hand.

    python3 tools/make-form-pdf.py form.pdf

Page 1: a text field, a multi-line text field, a check box, a radio group, a combo box, a
multi-select list box and a read-only field. Page 2: one more text field and some text, so
scrolling, search and Tab across pages can be tried. No dependencies.
"""

import sys

objs = []  # index + 1 = object number


def obj(body):
    objs.append(body)
    return len(objs)


def stream(dict_body, data):
    data = data.encode("latin-1")
    return obj(f"<< {dict_body} /Length {len(data)} >>\nstream\n".encode("latin-1") + data + b"\nendstream")


def esc(s):
    return s.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")


def text(x, y, size, s):
    return f"BT /F1 {size} Tf {x} {y} Td ({esc(s)}) Tj ET\n"


font = obj(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
zadb = obj(b"<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>")

# check box and radio appearances (on / off), 14 x 14
check_on = stream("/Type /XObject /Subtype /Form /BBox [0 0 14 14]",
                  "0 G 1.6 w 1 J 1 j 3 7.5 m 6 4.5 l 11 10.5 l S")
check_off = stream("/Type /XObject /Subtype /Form /BBox [0 0 14 14]", "")
radio_on = stream("/Type /XObject /Subtype /Form /BBox [0 0 14 14]",
                  "0 g 7 3.5 m 8.9 3.5 10.5 5.1 10.5 7 c 10.5 8.9 8.9 10.5 7 10.5 c "
                  "5.1 10.5 3.5 8.9 3.5 7 c 3.5 5.1 5.1 3.5 7 3.5 c f")
radio_off = stream("/Type /XObject /Subtype /Form /BBox [0 0 14 14]", "")

pages_num = len(objs) + 1  # reserved below, after the fields
objs.append(None)
acro_num = len(objs) + 1
objs.append(None)

fields = []
page1_annots = []
page2_annots = []
PAGE1 = len(objs) + 1  # page objects come right after; reserved now
objs.append(None)
PAGE2 = len(objs) + 1
objs.append(None)


def widget_field(page, rect, extra, annots):
    n = obj(f"<< /Type /Annot /Subtype /Widget /P {page} 0 R /Rect [{rect}] /F 4 "
            f"/MK << /BC [0.6 0.6 0.6] /BG [1 1 1] >> {extra} >>".encode("latin-1"))
    annots.append(n)
    fields.append(n)
    return n


DA = "/DA (/Helv 11 Tf 0 g)"
widget_field(PAGE1, "160 690 460 712", f"/FT /Tx /T (full_name) /TU (Full name) {DA}", page1_annots)
widget_field(PAGE1, "160 600 460 670", f"/FT /Tx /T (address) /TU (Address) /Ff 4096 {DA}", page1_annots)
widget_field(PAGE1, "160 560 174 574",
             f"/FT /Btn /T (agree) /TU (I agree) /V /Off /AS /Off "
             f"/AP << /N << /Yes {check_on} 0 R /Off {check_off} 0 R >> >>", page1_annots)

# radio group: a parent field with two widgets
kids = []
radio_parent_num = len(objs) + 1
objs.append(None)
for i, (x, state) in enumerate([(160, "male"), (260, "female")]):
    k = obj(f"<< /Type /Annot /Subtype /Widget /P {PAGE1} 0 R /Parent {radio_parent_num} 0 R "
            f"/Rect [{x} 520 {x + 14} 534] /F 4 /AS /Off /MK << /BC [0.6 0.6 0.6] >> "
            f"/AP << /N << /{state} {radio_on} 0 R /Off {radio_off} 0 R >> >> >>".encode("latin-1"))
    kids.append(k)
    page1_annots.append(k)
objs[radio_parent_num - 1] = (f"<< /FT /Btn /T (gender) /TU (Gender) /Ff 49152 /V /Off "
                              f"/Kids [{' '.join(f'{k} 0 R' for k in kids)}] >>").encode("latin-1")
fields.append(radio_parent_num)

widget_field(PAGE1, "160 470 360 492",
             f"/FT /Ch /T (country) /TU (Country) /Ff 131072 /Opt [(Vietnam) (Japan) (Korea) (USA)] "
             f"/V (Vietnam) {DA}", page1_annots)
widget_field(PAGE1, "160 360 360 450",
             f"/FT /Ch /T (languages) /TU (Languages) /Ff 2097152 "
             f"/Opt [(English) (Vietnamese) (Japanese) (French) (German)] {DA}", page1_annots)
widget_field(PAGE1, "160 320 360 342",
             f"/FT /Tx /T (form_id) /TU (Form ID) /Ff 1 /V (WP-2026-0042) {DA}", page1_annots)
widget_field(PAGE2, "160 690 460 712", f"/FT /Tx /T (signature_name) /TU (Name for signature) {DA}",
             page2_annots)

c1 = "".join([
    text(72, 750, 20, "Application form"),
    text(72, 697, 11, "Full name"),
    text(72, 655, 11, "Address"),
    text(72, 563, 11, "Agree"),
    text(180, 563, 11, "I agree to the terms"),
    text(72, 523, 11, "Gender"),
    text(180, 523, 11, "Male"),
    text(280, 523, 11, "Female"),
    text(72, 477, 11, "Country"),
    text(72, 437, 11, "Languages"),
    text(72, 327, 11, "Form ID"),
    text(72, 200, 9, "Fill in the fields above, then save. The form continues on page 2."),
])
c2 = "".join([
    text(72, 750, 20, "Signature"),
    text(72, 697, 11, "Name"),
    text(72, 640, 11, "Searchable words: invoice, signature, the end."),
])
s1 = stream("", c1)
s2 = stream("", c2)
res = f"<< /Font << /F1 {font} 0 R >> >>"
objs[PAGE1 - 1] = (f"<< /Type /Page /Parent {pages_num} 0 R /MediaBox [0 0 595 842] /Resources {res} "
                   f"/Contents {s1} 0 R /Annots [{' '.join(f'{a} 0 R' for a in page1_annots)}] >>").encode("latin-1")
objs[PAGE2 - 1] = (f"<< /Type /Page /Parent {pages_num} 0 R /MediaBox [0 0 595 842] /Resources {res} "
                   f"/Contents {s2} 0 R /Annots [{' '.join(f'{a} 0 R' for a in page2_annots)}] >>").encode("latin-1")
objs[pages_num - 1] = f"<< /Type /Pages /Kids [{PAGE1} 0 R {PAGE2} 0 R] /Count 2 >>".encode("latin-1")
helv = obj(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
objs[acro_num - 1] = (f"<< /Fields [{' '.join(f'{f} 0 R' for f in fields)}] /NeedAppearances false "
                      f"/DA (/Helv 11 Tf 0 g) /DR << /Font << /Helv {helv} 0 R /ZaDb {zadb} 0 R >> >> >>").encode("latin-1")
catalog = obj(f"<< /Type /Catalog /Pages {pages_num} 0 R /AcroForm {acro_num} 0 R >>".encode("latin-1"))

out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offsets = []
for i, body in enumerate(objs):
    offsets.append(len(out))
    out += f"{i + 1} 0 obj\n".encode() + body + b"\nendobj\n"
xref = len(out)
out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
for o in offsets:
    out += f"{o:010d} 00000 n \n".encode()
out += f"trailer\n<< /Size {len(objs) + 1} /Root {catalog} 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
with open(sys.argv[1] if len(sys.argv) > 1 else "form.pdf", "wb") as f:
    f.write(out)
