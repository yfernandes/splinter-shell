"""Writes icons.ttf: a font whose only ligature turns "power" into one icon. See README.md."""

from pathlib import Path

from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

LETTERS = list("ewopr")
GLYPHS = [".notdef", *LETTERS, "power"]


def square():
    pen = TTGlyphPen(None)
    pen.moveTo((100, 0))
    for point in [(100, 800), (900, 800), (900, 0)]:
        pen.lineTo(point)
    pen.closePath()
    return pen.glyph()


font = FontBuilder(1000, isTTF=True)
font.setupGlyphOrder(GLYPHS)
font.setupCharacterMap({ord(letter): letter for letter in LETTERS})
font.setupGlyf({name: square() for name in GLYPHS})
font.setupHorizontalMetrics({name: (1000, 100) for name in GLYPHS})
font.setupHorizontalHeader(ascent=800, descent=-200)
font.setupNameTable({"familyName": "Fixture Icons", "styleName": "Regular"})
font.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
font.setupPost()
addOpenTypeFeaturesFromString(font.font, "feature liga { sub p o w e r by power; } liga;")
font.save(Path(__file__).with_name("icons.ttf"))
