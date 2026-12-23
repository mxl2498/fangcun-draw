// The object model VBA macros for drawing suites use, for JavaScript
// compiled from VBA (see vg.rs and docs/behavior/vba.md). Lengths follow
// ActiveDocument.Unit (inches unless a macro sets it); the host works in
// page millimetres, y up from the page's lower left corner.

// ----- Constants ----------------------------------------------------------

// docs/behavior/vba.md lists which enumerations were checked against the
// published reference.
const __consts = {
  // cdrUnit
  cdrTenthMicron: 0, cdrInch: 1, cdrFoot: 2, cdrMillimeter: 3, cdrCentimeter: 4,
  cdrPixel: 5, cdrMile: 6, cdrMeter: 7, cdrKilometer: 8, cdrDidots: 9, cdrAgate: 10,
  cdrYard: 11, cdrPica: 12, cdrCicero: 13, cdrPoint: 14, cdrUnitQ: 15, cdrUnitH: 16,
  // cdrReferencePoint
  cdrTopRight: 1, cdrTopMiddle: 2, cdrTopLeft: 3, cdrMiddleLeft: 4, cdrBottomLeft: 5,
  cdrBottomMiddle: 6, cdrBottomRight: 7, cdrMiddleRight: 8, cdrCenter: 9,
  // cdrShapeType
  cdrNoShape: 0, cdrRectangleShape: 1, cdrEllipseShape: 2, cdrCurveShape: 3,
  cdrPolygonShape: 4, cdrBitmapShape: 5, cdrTextShape: 6, cdrGroupShape: 7,
  cdrSelectionShape: 8, cdrGuidelineShape: 9, cdrBlendGroupShape: 10,
  cdrExtrudeGroupShape: 11, cdrOLEObjectShape: 12, cdrContourGroupShape: 13,
  cdrLinearDimensionShape: 14, cdrBevelGroupShape: 15, cdrDropShadowGroupShape: 16,
  cdr3DObjectShape: 17, cdrArtisticMediaGroupShape: 18, cdrConnectorShape: 19,
  cdrMeshFillShape: 20, cdrCustomShape: 21, cdrCustomEffectGroupShape: 22,
  cdrSymbolShape: 23, cdrHTMLFormObjectShape: 24, cdrHTMLActiveObjectShape: 25,
  cdrPerfectShape: 26, cdrEPSShape: 27,
  // cdrLinearDimensionType
  cdrDimensionHorizontal: 0, cdrDimensionVertical: 1, cdrDimensionSlanted: 2,
  // cdrFillType
  cdrNoFill: 0, cdrUniformFill: 1, cdrFountainFill: 2, cdrPostscriptFill: 3,
  cdrTextureFill: 8, cdrPatternFill: 9, cdrHatchFill: 10,
  // cdrFountainFillType
  cdrLinearFountainFill: 1, cdrRadialFountainFill: 2, cdrConicalFountainFill: 3,
  cdrSquareFountainFill: 4,
  // cdrColorType
  cdrColorPantone: 1, cdrColorCMYK: 2, cdrColorCMY: 4, cdrColorRGB: 5, cdrColorHSB: 6,
  cdrColorHLS: 7, cdrColorBlackAndWhite: 8, cdrColorGray: 9, cdrColorYIQ: 11,
  cdrColorLab: 12, cdrColorPantoneHex: 14, cdrColorRegistration: 20, cdrColorUserInk: 22,
  cdrColorSpot: 25, cdrColorMultiChannel: 26, cdrColorMixed: 99,
  // cdrOutlineType
  cdrNoOutline: 0, cdrOutline: 1, cdrEnhancedOutline: 2,
  // cdrOutlineLineJoin
  cdrOutlineMiterLineJoin: 0, cdrOutlineRoundLineJoin: 1, cdrOutlineBevelLineJoin: 2,
  // cdrOutlineLineCaps
  cdrOutlineUndefinedLineCaps: -1, cdrOutlineButtLineCaps: 0, cdrOutlineRoundLineCaps: 1,
  cdrOutlineSquareLineCaps: 2,
  // cdrFlipAxes
  cdrFlipHorizontal: 1, cdrFlipVertical: 2, cdrFlipBoth: 3,
  // cdrAlignType
  cdrAlignLeft: 1, cdrAlignRight: 2, cdrAlignHCenter: 3, cdrAlignTop: 4,
  cdrAlignBottom: 8, cdrAlignVCenter: 12,
  // cdrAlignDistributeH
  cdrAlignDistributeHNone: 0, cdrAlignDistributeHAlignRight: 1, cdrAlignDistributeHAlignLeft: 2,
  cdrAlignDistributeHAlignCenter: 3, cdrAlignDistributeHDistributeRight: 4,
  cdrAlignDistributeHDistributeLeft: 5, cdrAlignDistributeHDistributeCenter: 6,
  cdrAlignDistributeHDistributeSpacing: 7,
  // cdrAlignDistributeV
  cdrAlignDistributeVNone: 0, cdrAlignDistributeVAlignTop: 1, cdrAlignDistributeVAlignBottom: 2,
  cdrAlignDistributeVAlignCenter: 3, cdrAlignDistributeVDistributeTop: 4,
  cdrAlignDistributeVDistributeBottom: 5, cdrAlignDistributeVDistributeCenter: 6,
  cdrAlignDistributeVDistributeSpacing: 7,
  // cdrAlignShapesTo
  cdrAlignShapesToLastSelected: 0, cdrAlignShapesToEdgeOfPage: 1,
  cdrAlignShapesToCenterOfPage: 2, cdrAlignShapesToGrid: 3, cdrAlignShapesToPoint: 4,
  // cdrDistributeArea
  cdrDistributeToSelection: 0, cdrDistributeToPage: 1, cdrDistributeToRect: 2,
  // cdrAlignment (text)
  cdrNoAlignment: 0, cdrLeftAlignment: 1, cdrRightAlignment: 2, cdrCenterAlignment: 3,
  cdrFullJustifyAlignment: 4, cdrForceJustifyAlignment: 5, cdrMixedAlignment: 6,
  // cdrTextType
  cdrArtisticText: 0, cdrParagraphText: 1, cdrArtisticFittedText: 2, cdrParagraphFittedText: 3,
  // cdrFontLine
  cdrNoFontLine: 0, cdrSingleThinFontLine: 1, cdrSingleThinWordFontLine: 2,
  cdrSingleThickFontLine: 3, cdrSingleThickWordFontLine: 4, cdrDoubleThinFontLine: 5,
  cdrDoubleThinWordFontLine: 6, cdrMixedFontLine: 7,
  // cdrFontCase
  cdrNormalFontCase: 0, cdrSmallCapsFontCase: 1, cdrAllCapsFontCase: 2, cdrMixedFontCase: 3,
  // cdrNodeType
  cdrCuspNode: 0, cdrSmoothNode: 1, cdrSymmetricalNode: 2,
  // cdrSegmentType
  cdrLineSegment: 0, cdrCurveSegment: 1, cdrMixedSegments: 2,
  // cdrSegmentOffsetType
  cdrParamSegmentOffset: 0, cdrRelativeSegmentOffset: 1, cdrAbsoluteSegmentOffset: 2,
  // cdrPageOrientation
  cdrPortrait: 0, cdrLandscape: 1,
  // cdrExportRange
  cdrCurrentPage: 0, cdrAllPages: 1, cdrSelection: 2, cdrPageRange: 3,
  // cdrFilter
  cdrAutoSense: 0, cdrBMP: 769, cdrPCX: 770, cdrTGA: 771, cdrTIFF: 772, cdrGIF: 773,
  cdrJPEG: 774, cdrPCD: 775, cdrSCT: 776, cdrICO: 784, cdrCUR: 785, cdrEXE: 786,
  cdrIMG: 787, cdrPSD: 788, cdrPP4: 789, cdrMAC: 791, cdrOS2BMP: 792, cdrWI: 793,
  cdrWVL: 793, cdrCAL: 800, cdrDCS: 801, cdrPNG: 802, cdrPP5: 803, cdrEPSPhotoPaint: 804,
  cdrFPX: 806, cdrRIFF: 807, cdrXPM: 809, cdrXCF: 816, cdrJPG2000Import: 818, cdrPPF: 819,
  cdrJP2: 820, cdrJPC: 821, cdrPSP: 822, cdrRAW: 823, cdrWEBP: 825, cdrCGM: 1280,
  cdrHPGL: 1281, cdrPLT: 1281, cdrGEM: 1284, cdrWPG: 1287, cdrPSEncapsulated: 1289,
  cdrEPS: 1289, cdrPSInterpreted: 1290, cdrMET: 1291, cdrNAP: 1292, cdrPICT: 1293,
  cdrWMF: 1294, cdrDXF: 1296, cdrEMF: 1300, cdrTTF: 1302, cdrAT1: 1303, cdrAI: 1305,
  cdrVSD: 1315, cdrDWG: 1328, cdrFMV: 1329, cdrPDF: 1333, cdrAI9: 1333, cdrPIC: 1334,
  cdrDRW: 1339, cdrDSF: 1339, cdrSWF: 1343, cdrFH: 1344, cdrSVG: 1345, cdrSVGZ: 1347,
  cdrPUB: 1349, cdrAVI: 1536, cdrQTM: 1542, cdrPPT: 1548, cdrHTML: 1557,
  cdrGIFAnimation: 1558, cdr3DMF: 1559, cdrQTVR: 1560, cdrCMX6: 1793, cdrCMX5: 1794,
  cdrCDR: 1795, cdrCDX: 1796, cdrCPX: 1797, cdrCPT8: 1799, cdrCDT: 1800, cdrPAT: 1801,
  cdrCLK: 1802, cdrDES: 1805, cdrSHW: 1806, cdrCPT: 1808, cdrCPT9: 1808, cdrCPT10: 1808,
  cdrCPT11: 1808, cdrCSL: 1810, cdrCMX64: 1811, cdrTXT: 2048, cdrWord95: 2049,
  cdrWord2: 2050, cdrWord55: 2051, cdrMacWord5: 2052, cdrRTF: 2053, cdrWP9: 2055,
  cdrWPD: 2055, cdrWP51: 2056, cdrWP50: 2057, cdrWP4: 2058, cdrWSW: 2059, cdrWS7: 2060,
  cdrWS2000: 2061, cdrWSD: 2061, cdrXY: 2062, cdrSAM: 2063, cdrXLS: 2064, cdrWKS: 2066,
  cdrQuattroPro: 2067, cdrDOC: 2068, cdrWord2000: 2068, cdrWS6: 2163, cdrWS4: 2164,
  cdrMIF: 2165, cdrWPM: 2166, cdrCGZ: 2315,
  // cdrTraceType
  cdrTraceLineArt: 0, cdrTraceLogo: 1, cdrTraceDetailedLogo: 2, cdrTraceClipart: 3,
  cdrTraceLowQualityImage: 4, cdrTraceHighQualityImage: 5, cdrTraceTechnical: 6,
  cdrTraceLineDrawing: 7,
  // cdrImageType
  cdrBlackAndWhiteImage: 0, cdr16ColorsImage: 1, cdrGrayscaleImage: 2,
  cdrPalettedImage: 3, cdrRGBColorImage: 4, cdrCMYKColorImage: 5, cdrDuotoneImage: 6,
  cdrLABImage: 7, cdrCMYKMultiChannelImage: 8, cdrRGBMultiChannelImage: 9,
  cdrSpotMultiChannelImage: 10,
  // cdrTriState
  cdrTrue: -1, cdrFalse: 0, cdrUndefined: -2,
  // cdrTransparencyType
  cdrNoTransparency: 0, cdrUniformTransparency: 1, cdrFountainTransparency: 2,
  cdrPatternTransparency: 3, cdrTextureTransparency: 4,
  // cdrTransparencyAppliedTo
  cdrApplyToFill: 0, cdrApplyToOutline: 1, cdrApplyToFillAndOutline: 2,
  // cdrMergeMode
  cdrMergeNormal: 0, cdrMergeAND: 1, cdrMergeOR: 2, cdrMergeXOR: 3, cdrMergeInvert: 6,
  cdrMergeAdd: 7, cdrMergeSubtract: 8, cdrMergeMultiply: 9, cdrMergeDivide: 10,
  cdrMergeIfLighter: 11, cdrMergeIfDarker: 12, cdrMergeTexturize: 13, cdrMergeColor: 14,
  cdrMergeHue: 15, cdrMergeSaturation: 16, cdrMergeLightness: 17, cdrMergeRed: 18,
  cdrMergeGreen: 19, cdrMergeBlue: 20, cdrMergeDifference: 24, cdrMergeBehind: 27,
  cdrMergeScreen: 28, cdrMergeOverlay: 29, cdrMergeSoftlight: 30, cdrMergeHardlight: 31,
  cdrMergeDodge: 33, cdrMergeBurn: 34, cdrMergeExclusion: 36,
  // cdrEffectType
  cdrBlend: 0, cdrExtrude: 1, cdrEnvelope: 2, cdrTextOnPath: 3, cdrControlPath: 4,
  cdrDropShadow: 5, cdrContour: 6, cdrDistortion: 7, cdrPerspective: 8, cdrLens: 9,
  cdrCustomEffect: 10, cdrInnerShadow: 11,
  // cdrLensType
  cdrLensBrighten: 0, cdrLensColorAdd: 1, cdrLensColorLimit: 2, cdrLensCustomColorMap: 3,
  cdrLensFishEye: 4, cdrLensHeatMap: 5, cdrLensInvert: 6, cdrLensMagnify: 7,
  cdrLensTintedGrayscale: 8, cdrLensTransparency: 9, cdrLensWireframe: 10,
  // cdrViewType
  cdrSimpleWireframeView: 0, cdrWireframeView: 1, cdrDraftView: 2, cdrNormalView: 3,
  cdrEnhancedView: 4, cdrEnhancedViewWithOverprints: 5, cdrPixelView: 6,
  // cdrAntiAliasingType
  cdrNoAntiAliasing: 0, cdrNormalAntiAliasing: 1, cdrSupersampling: 2,
  // cdrTextLanguage (Windows language ids)
  cdrLanguageNone: 0, cdrEnglishUS: 1033, cdrEnglishUK: 2057, cdrRussian: 1049,
  cdrGerman: 1031, cdrFrench: 1036, cdrSpanish: 1034, cdrItalian: 1040,
  cdrPortuguese: 2070, cdrBrazilianPortuguese: 1046,
  // cdrImportMode
  cdrImportFull: 0,
  // cdrCursorShape
  cdrCursorWinAppStarting: 0, cdrCursorWinArrow: 1, cdrCursorWinCross: 2,
  cdrCursorWinHelp: 3, cdrCursorWinIbeam: 4, cdrCursorSmallcrosshair: 301,
  cdrCursorPick: 305, cdrCursorPickNone: 305, cdrCursorEyeDrop: 326,
  cdrCursorExtPick: 351, cdrCursorPickOvertarget: 396,
  // cdrFileVersion
  cdrCurrentVersion: 0,
  // cdrShapeLinkType
  cdrLinkAllConnections: 0,
  // cdrCompressionType
  cdrCompressionNone: 0, cdrCompressionLZW: 1,
};
for (const k in __consts) globalThis[k] = __consts[k];

const __filterExt = { [cdrCDR]: 'cdr', [cdrPNG]: 'png', [cdrJPEG]: 'jpg', [cdrBMP]: 'bmp',
  [cdrTIFF]: 'tif', [cdrGIF]: 'gif', [cdrPDF]: 'pdf', [cdrSVG]: 'svg', [cdrEPS]: 'eps',
  [cdrPSInterpreted]: 'ps', [cdrWEBP]: 'webp', [cdrAI]: 'ai', [cdrDXF]: 'dxf', [cdrEMF]: 'emf',
  [cdrWMF]: 'wmf', [cdrPLT]: 'plt' };

// ----- Units and geometry -------------------------------------------------

const __vg = { unit: cdrInch, ref: cdrCenter, rot: new Map(), optimization: false,
  events: true, groupDepth: 0 };
const __mmPer = { 0: 0.0001, 1: 25.4, 2: 304.8, 3: 1, 4: 10, 5: 25.4 / 96, 6: 1609344,
  7: 1000, 8: 1000000, 9: 0.376065, 10: 25.4 / 14, 11: 914.4, 12: 25.4 / 6, 13: 4.51165,
  14: 25.4 / 72, 15: 0.25, 16: 0.25 };
function __f() { return __mmPer[__vg.unit] || 25.4; }
function __mm(v) { return Number(v) * __f(); }
// A point argument in page millimetres: [x, y], {x, y}, or anything
// with PositionX/PositionY (a snap point, a node, a shape).
function __pt(p) {
  if (Array.isArray(p)) return [__mm(p[0]), __mm(p[1])];
  if (p && p.PositionX !== undefined) return [__mm(p.PositionX), __mm(p.PositionY)];
  if (p && p.x !== undefined) return [__mm(p.x), __mm(p.y)];
  throw new Error('a dimension needs points');
}
function __un(mm) { return mm / __f(); }
function __ids(x) {
  if (x === undefined || x === null) return [];
  if (typeof x._ids === 'function') return x._ids();
  if (Array.isArray(x)) return x.flatMap(__ids);
  return [];
}
function __refPoint(b, ref) {
  const cx = (b.x0 + b.x1) / 2, cy = (b.y0 + b.y1) / 2;
  switch (ref === undefined ? __vg.ref : ref) {
    case 1: return [b.x1, b.y1];
    case 2: return [cx, b.y1];
    case 3: return [b.x0, b.y1];
    case 4: return [b.x0, cy];
    case 5: return [b.x0, b.y0];
    case 6: return [cx, b.y0];
    case 7: return [b.x1, b.y0];
    case 8: return [b.x1, cy];
    default: return [cx, cy];
  }
}
const __M = {
  move: (dx, dy) => [1, 0, 0, 1, dx, dy],
  scale: (cx, cy, sx, sy) => [sx, 0, 0, sy, cx - sx * cx, cy - sy * cy],
  rotate: (deg, cx, cy) => {
    const r = deg * Math.PI / 180, c = Math.cos(r), s = Math.sin(r);
    return [c, s, -s, c, cx - c * cx + s * cy, cy - s * cx - c * cy];
  },
  skew: (ax, ay, cx, cy) => {
    const kx = Math.tan(ax * Math.PI / 180), ky = Math.tan(ay * Math.PI / 180);
    return [1, ky, kx, 1, -kx * cy, -ky * cx];
  },
};
function __xf(ids, m) { if (ids.length) __call('vg_transform', { ids: ids, m: m }); }
function __iter(list) { return list[Symbol.iterator](); }

// ----- Color --------------------------------------------------------------

const __colorType = { rgb: cdrColorRGB, cmyk: cdrColorCMYK, gray: cdrColorGray, hsb: cdrColorHSB,
  hsl: cdrColorHLS, lab: cdrColorLab, yiq: cdrColorYIQ, registration: cdrColorRegistration,
  spot: cdrColorSpot };
class Color {
  constructor(v, bind) { this.v = v || { model: 'rgb', r: 0, g: 0, b: 0 }; this._bind = bind || null; }
  _set(v) { this.v = v; if (this._bind) this._bind(v); }
  _conv(model) { return __call('vg_color', { color: this.v, model: model }); }
  get Type() { return __colorType[this.v.model] || cdrColorRGB; }
  RGBAssign(Red, Green, Blue) { this._set({ model: 'rgb', r: Red / 255, g: Green / 255, b: Blue / 255 }); }
  CMYKAssign(Cyan, Magenta, Yellow, Black) {
    this._set({ model: 'cmyk', c: Cyan / 100, m: Magenta / 100, y: Yellow / 100, k: Black / 100 });
  }
  CMYAssign(Cyan, Magenta, Yellow) { this.CMYKAssign(Cyan * 100 / 255, Magenta * 100 / 255, Yellow * 100 / 255, 0); }
  GrayAssign(GrayValue) { this._set({ model: 'gray', v: GrayValue / 255 }); }
  BWAssign(White) { this._set({ model: 'gray', v: White ? 1 : 0 }); }
  HSBAssign(Hue, Saturation, Brightness) {
    this._set({ model: 'hsb', h: Hue, s: Saturation / 100, b: Brightness / 100 });
  }
  HLSAssign(Hue, Lightness, Saturation) {
    this._set({ model: 'hsl', h: Hue, s: Saturation / 100, l: Lightness / 100 });
  }
  LabAssign(L, A, B) { this._set({ model: 'lab', l: L, a: A, b: B }); }
  RegistrationAssign() { this._set({ model: 'registration' }); }
  CopyAssign(Color) { this._set(JSON.parse(JSON.stringify(Color.v))); }
  StringAssign(ColorString) { this._set(__parseColor(ColorString).v); }
  ConvertToRGB() { this._set(this._conv('RGB').color); }
  ConvertToCMYK() { this._set(this._conv('CMYK').color); }
  ConvertToGray() { this._set(this._conv('Grayscale').color); }
  ConvertToHSB() { this._set(this._conv('HSB').color); }
  ConvertTo(ColorModel) {
    const m = { 2: 'CMYK', 5: 'RGB', 6: 'HSB', 7: 'HSL', 9: 'Grayscale', 12: 'Lab', 11: 'YIQ' }[ColorModel];
    if (m) this._set(this._conv(m).color);
  }
  get _rgb() { return this._conv('RGB').rgb; }
  get RGBRed() { return this._rgb[0]; }
  get RGBGreen() { return this._rgb[1]; }
  get RGBBlue() { return this._rgb[2]; }
  set RGBRed(v) { const c = this._rgb; this.RGBAssign(v, c[1], c[2]); }
  set RGBGreen(v) { const c = this._rgb; this.RGBAssign(c[0], v, c[2]); }
  set RGBBlue(v) { const c = this._rgb; this.RGBAssign(c[0], c[1], v); }
  get RGBValue() { const c = this._rgb; return c[0] + c[1] * 256 + c[2] * 65536; }
  set RGBValue(v) { this.RGBAssign(v & 255, (v >> 8) & 255, (v >> 16) & 255); }
  get _cmyk() { const c = this.v.model === 'cmyk' ? this.v : this._conv('CMYK').color; return c; }
  get CMYKCyan() { return Math.round(this._cmyk.c * 100); }
  get CMYKMagenta() { return Math.round(this._cmyk.m * 100); }
  get CMYKYellow() { return Math.round(this._cmyk.y * 100); }
  get CMYKBlack() { return Math.round(this._cmyk.k * 100); }
  set CMYKCyan(v) { const c = this._cmyk; this.CMYKAssign(v, c.m * 100, c.y * 100, c.k * 100); }
  set CMYKMagenta(v) { const c = this._cmyk; this.CMYKAssign(c.c * 100, v, c.y * 100, c.k * 100); }
  set CMYKYellow(v) { const c = this._cmyk; this.CMYKAssign(c.c * 100, c.m * 100, v, c.k * 100); }
  set CMYKBlack(v) { const c = this._cmyk; this.CMYKAssign(c.c * 100, c.m * 100, c.y * 100, v); }
  get Gray() { const c = this.v.model === 'gray' ? this.v : this._conv('Grayscale').color; return Math.round(c.v * 255); }
  get HSBHue() { return this._conv('HSB').color.h; }
  get HSBSaturation() { return Math.round(this._conv('HSB').color.s * 100); }
  get HSBBrightness() { return Math.round(this._conv('HSB').color.b * 100); }
  get HexValue() { return this._conv('RGB').hex; }
  set HexValue(h) { this._set(__parseColor(h).v); }
  get Name() { return this.v.model === 'spot' ? 'Spot ' + this.v.ink : ''; }
  get IsSpot() { return this.v.model === 'spot'; }
  get IsCMYK() { return this.v.model === 'cmyk'; }
  IsSame(Color) {
    const a = this._rgb, b = Color._rgb;
    return a[0] === b[0] && a[1] === b[1] && a[2] === b[2];
  }
  toString() { return this.HexValue; }
}
function __parseColor(s) {
  s = String(s || '').trim();
  const c = new Color();
  let m;
  if ((m = /^#?([0-9a-f]{6})$/i.exec(s))) {
    const n = parseInt(m[1], 16);
    c.RGBAssign((n >> 16) & 255, (n >> 8) & 255, n & 255);
  } else if ((m = /^RGB\d*,[^,]*,(\d+),(\d+),(\d+)/i.exec(s))) {
    c.RGBAssign(+m[1], +m[2], +m[3]);
  } else if ((m = /^CMYK\d*,[^,]*,(\d+),(\d+),(\d+),(\d+)/i.exec(s))) {
    c.CMYKAssign(+m[1], +m[2], +m[3], +m[4]);
  } else if ((m = /^GRAY\d*,[^,]*,(\d+)/i.exec(s))) {
    c.GrayAssign(+m[1]);
  }
  return c;
}

// ----- Fill, outline, transparency ---------------------------------------

const __fillType = { none: cdrNoFill, solid: cdrUniformFill, fountain: cdrFountainFill,
  pattern: cdrPatternFill, texture: cdrTextureFill, mesh: cdrUniformFill };
function __plain(f) { const o = Object.assign({}, f); delete o.fill; return o; }
class Fill {
  constructor(owner) { this.o = owner; }
  get _f() { const ids = this.o._ids(); return ids.length ? __call('vg_info', { id: ids[0] }).fill : { fill: 'none' }; }
  _put(fill) { __call('vg_set_fill', { ids: this.o._ids(), fill: fill }); }
  get Type() { return __fillType[this._f.fill] === undefined ? cdrNoFill : __fillType[this._f.fill]; }
  get UniformColor() {
    const f = this._f;
    const v = f.fill === 'solid' ? __plain(f) : { model: 'rgb', r: 0, g: 0, b: 0 };
    return new Color(v, (nv) => this._put(Object.assign({ fill: 'solid' }, nv)));
  }
  set UniformColor(c) { this.ApplyUniformFill(c); }
  ApplyNoFill() { this._put({ fill: 'none' }); }
  ApplyUniformFill(Color) { this._put(Object.assign({ fill: 'solid' }, Color.v)); }
  ApplyFountainFill(StartColor, EndColor, Type, Angle, Steps, EdgePad, MidPoint, BlendType, CenterOffsetX, CenterOffsetY) {
    const from = (StartColor || new Color()).v;
    const to = (EndColor || new Color({ model: 'rgb', r: 1, g: 1, b: 1 })).v;
    for (const id of this.o._ids()) __call('set_fountain', { id: id, from: from, to: to, angle: Angle || 0 });
  }
  CopyAssign(SourceFill) { this._put(SourceFill._f); }
}
function __defaultStroke() { return __call('vg_default_stroke', {}); }
class OutlineStyle {
  constructor(outline) { this.ol = outline; }
  get DashCount() { const s = this.ol._s; return s && s.dash ? s.dash.length / 2 : 0; }
  get DashLength() { const s = this.ol._s; return s && s.dash && s.dash.length ? s.dash[0] : 0; }
  GetDashAndGapLength(Index) { const s = this.ol._s; return s && s.dash ? [s.dash[2 * (Index - 1)], s.dash[2 * (Index - 1) + 1]] : [0, 0]; }
  SetDashes(...lengths) { const s = this.ol._s || __defaultStroke(); s.dash = lengths.map(Number); this.ol._put(s); }
}
class Outline {
  constructor(owner) { this.o = owner; }
  get _s() { const ids = this.o._ids(); return ids.length ? __call('vg_info', { id: ids[0] }).stroke : null; }
  _put(st) { __call('vg_set_stroke', { ids: this.o._ids(), stroke: st }); }
  get Type() { return this._s ? cdrOutline : cdrNoOutline; }
  set Type(t) { if (t === cdrNoOutline) this.SetNoOutline(); else if (!this._s) this._put(__defaultStroke()); }
  get Width() { const s = this._s; return s ? __un(s.width) : 0; }
  set Width(w) { const s = this._s || __defaultStroke(); s.width = __mm(w); this._put(s); }
  get Color() {
    const s = this._s;
    return new Color(s ? s.color : { model: 'rgb', r: 0, g: 0, b: 0 },
      (nv) => { const t = this._s || __defaultStroke(); t.color = nv; this._put(t); });
  }
  set Color(c) { const s = this._s || __defaultStroke(); s.color = c.v; this._put(s); }
  get Style() { return new OutlineStyle(this); }
  get LineCaps() { const s = this._s; return s ? ({ butt: 0, round: 1, square: 2 }[s.cap] || 0) : 0; }
  set LineCaps(v) { const s = this._s || __defaultStroke(); s.cap = ['butt', 'round', 'square'][v] || 'butt'; this._put(s); }
  get LineJoin() { const s = this._s; return s ? ({ miter: 0, round: 1, bevel: 2 }[s.join] || 0) : 0; }
  set LineJoin(v) { const s = this._s || __defaultStroke(); s.join = ['miter', 'round', 'bevel'][v] || 'miter'; this._put(s); }
  get StartArrow() { return null; }
  set StartArrow(v) { }
  get EndArrow() { return null; }
  set EndArrow(v) { }
  SetNoOutline() { this._put(null); }
  SetProperties(Width, Style, Color, StartArrow, EndArrow, BehindFill, ScaleWithShape, LineCaps, LineJoin, NibAngle, NibStretch, DashDotLength, PenWidth, MiterLimit, Justification) {
    const s = this._s || __defaultStroke();
    if (Width !== undefined && Width !== null && Width >= 0) s.width = __mm(Width);
    // A style from OutlineStyles (#1255).
    if (Style && Array.isArray(Style._dash)) s.dash = Style._dash.slice();
    if (Color && Color.v) s.color = Color.v;
    if (BehindFill !== undefined && BehindFill !== null) s.behind_fill = !!BehindFill;
    if (ScaleWithShape !== undefined && ScaleWithShape !== null) s.scale_with_object = !!ScaleWithShape;
    if (LineCaps !== undefined && LineCaps !== null) s.cap = ['butt', 'round', 'square'][LineCaps] || 'butt';
    if (LineJoin !== undefined && LineJoin !== null) s.join = ['miter', 'round', 'bevel'][LineJoin] || 'miter';
    if (NibAngle !== undefined && NibAngle !== null) s.nib_angle = Number(NibAngle);
    if (NibStretch !== undefined && NibStretch !== null) s.stretch = Math.max(0.01, Math.min(1, Number(NibStretch) / 100));
    this._put(s);
  }
  CopyAssign(SourceOutline) { this._put(SourceOutline._s); }
}
class Transparency {
  constructor(owner) { this.o = owner; }
  get Type() { return this.Uniform > 0 ? 1 : 0; }
  get Uniform() { const ids = this.o._ids(); return ids.length ? Math.round((1 - __call('vg_info', { id: ids[0] }).opacity) * 100) : 0; }
  set Uniform(v) { this.ApplyUniformTransparency(v); }
  ApplyUniformTransparency(Value) { __call('vg_props', { ids: this.o._ids(), opacity: 1 - Value / 100 }); }
  ApplyNoTransparency() { __call('vg_props', { ids: this.o._ids(), opacity: 1 }); }
}

// ----- Geometry shared by shapes, ranges and the selection ---------------

class __Geo {
  _b() { return __call('vg_bounds', { ids: this._ids() }); }
  // The dimensions among these objects: their label's size in points,
  // and any setting of their style by the name it is saved with (#4026).
  get LabelSize() { const ids = this._ids(); const s = ids.length ? __call('dimension_style', { id: ids[0] }) : null; return s ? s.text_size : 0; }
  set LabelSize(v) { this.SetDimensionStyle({ text_size: Number(v) }); }
  SetDimensionStyle(style) { return __call('set_dimension_style', { ids: this._ids(), style: style }).count; }
  _rp(ref) { return __refPoint(this._b(), ref); }
  get PositionX() { return __un(this._rp()[0]); }
  get PositionY() { return __un(this._rp()[1]); }
  set PositionX(v) { this.SetPosition(v, this.PositionY); }
  set PositionY(v) { this.SetPosition(this.PositionX, v); }
  get SizeWidth() { const b = this._b(); return __un(b.x1 - b.x0); }
  get SizeHeight() { const b = this._b(); return __un(b.y1 - b.y0); }
  set SizeWidth(v) { this.SetSize(v, this.SizeHeight); }
  set SizeHeight(v) { this.SetSize(this.SizeWidth, v); }
  get LeftX() { return __un(this._b().x0); }
  get RightX() { return __un(this._b().x1); }
  get TopY() { return __un(this._b().y1); }
  get BottomY() { return __un(this._b().y0); }
  get CenterX() { const b = this._b(); return __un((b.x0 + b.x1) / 2); }
  get CenterY() { const b = this._b(); return __un((b.y0 + b.y1) / 2); }
  set LeftX(v) { __xf(this._ids(), __M.move(__mm(v) - this._b().x0, 0)); }
  set RightX(v) { __xf(this._ids(), __M.move(__mm(v) - this._b().x1, 0)); }
  set TopY(v) { __xf(this._ids(), __M.move(0, __mm(v) - this._b().y1)); }
  set BottomY(v) { __xf(this._ids(), __M.move(0, __mm(v) - this._b().y0)); }
  set CenterX(v) { const b = this._b(); __xf(this._ids(), __M.move(__mm(v) - (b.x0 + b.x1) / 2, 0)); }
  set CenterY(v) { const b = this._b(); __xf(this._ids(), __M.move(0, __mm(v) - (b.y0 + b.y1) / 2)); }
  GetPosition() { return [this.PositionX, this.PositionY]; }
  GetSize() { return [this.SizeWidth, this.SizeHeight]; }
  GetBoundingBox(x, y, Width, Height, UseOutline) {
    const b = UseOutline ? __call('vg_bounds', { ids: this._ids(), outline: true }) : this._b();
    return [__un(b.x0), __un(b.y0), __un(b.x1 - b.x0), __un(b.y1 - b.y0)];
  }
  SetPosition(PositionX, PositionY) {
    const p = this._rp();
    __xf(this._ids(), __M.move(__mm(PositionX) - p[0], __mm(PositionY) - p[1]));
  }
  SetSize(Width, Height) {
    const b = this._b(), w = b.x1 - b.x0, h = b.y1 - b.y0;
    let sx = Width ? __mm(Width) / (w || 1e-9) : 0;
    let sy = Height ? __mm(Height) / (h || 1e-9) : 0;
    if (!sx && !sy) return;
    if (!sx) sx = sy;
    if (!sy) sy = sx;
    const p = __refPoint(b);
    __xf(this._ids(), __M.scale(p[0], p[1], sx, sy));
  }
  SetSizeEx(CenterX, CenterY, Width, Height) {
    const b = this._b(), w = b.x1 - b.x0, h = b.y1 - b.y0;
    let sx = Width ? __mm(Width) / (w || 1e-9) : 0;
    let sy = Height ? __mm(Height) / (h || 1e-9) : 0;
    if (!sx) sx = sy || 1;
    if (!sy) sy = sx;
    __xf(this._ids(), __M.scale(__mm(CenterX), __mm(CenterY), sx, sy));
  }
  SetBoundingBox(x, y, Width, Height, KeepAspect, ReferencePoint) {
    const b = this._b(), w = b.x1 - b.x0, h = b.y1 - b.y0;
    let sx = __mm(Width) / (w || 1e-9), sy = __mm(Height) / (h || 1e-9);
    if (KeepAspect) { sx = sy = Math.min(sx, sy); }
    __xf(this._ids(), [sx, 0, 0, sy, __mm(x) - sx * b.x0, __mm(y) - sy * b.y0]);
  }
  Move(DeltaX, DeltaY) { __xf(this._ids(), __M.move(__mm(DeltaX || 0), __mm(DeltaY || 0))); }
  _center() { const b = this._b(); return [(b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2]; }
  Rotate(Angle) { const c = this._rotCenter(); __xf(this._ids(), __M.rotate(Angle, c[0], c[1])); }
  RotateEx(Angle, CenterX, CenterY) { __xf(this._ids(), __M.rotate(Angle, __mm(CenterX), __mm(CenterY))); }
  _rotCenter() { return this._center(); }
  Skew(AngleX, AngleY) { const c = this._center(); __xf(this._ids(), __M.skew(AngleX || 0, AngleY || 0, c[0], c[1])); }
  SkewEx(AngleX, AngleY, CenterX, CenterY) { __xf(this._ids(), __M.skew(AngleX || 0, AngleY || 0, __mm(CenterX), __mm(CenterY))); }
  Stretch(StretchX, StretchY, StretchCharactersSize) {
    const p = this._rp();
    __xf(this._ids(), __M.scale(p[0], p[1], StretchX, StretchY === undefined ? StretchX : StretchY));
  }
  StretchEx(CenterX, CenterY, StretchX, StretchY) {
    __xf(this._ids(), __M.scale(__mm(CenterX), __mm(CenterY), StretchX, StretchY === undefined ? StretchX : StretchY));
  }
  Flip(Axes) {
    const c = this._center();
    __xf(this._ids(), __M.scale(c[0], c[1], Axes & 1 ? -1 : 1, Axes & 2 ? -1 : 1));
  }
  get Fill() { return new Fill(this); }
  get Outline() { return new Outline(this); }
  get Transparency() { return new Transparency(this); }
  ApplyUniformFill(Color) { this.Fill.ApplyUniformFill(Color); }
  ApplyNoFill() { this.Fill.ApplyNoFill(); }
  SetOutlineProperties(Width, Style, Color) { this.Outline.SetProperties(Width, Style, Color); }
  Delete() { __call('vg_delete', { ids: this._ids() }); }
  ConvertToCurves() { for (const id of this._ids()) __call('convert_to_curves', { id: id }); }
  AddToSelection() { __call('select', { ids: this._ids(), add: true }); }
  RemoveFromSelection() { const drop = this._ids(); __call('select', { ids: __call('selection', {}).ids.filter(i => !drop.includes(i)), add: false }); }
  CreateSelection() { __call('select', { ids: this._ids(), add: false }); }
  OrderToFront() { __call('vg_order', { ids: this._ids(), op: 'front' }); }
  OrderToBack() { __call('vg_order', { ids: this._ids().slice().reverse(), op: 'back' }); }
  OrderForwardOne() { __call('vg_order', { ids: this._ids().slice().reverse(), op: 'forward' }); }
  OrderBackOne() { __call('vg_order', { ids: this._ids(), op: 'backward' }); }
  OrderFrontOf(Shape) { __call('vg_order', { ids: this._ids(), op: 'front_of', ref: __ids(Shape)[0] }); }
  OrderBackOf(Shape) { __call('vg_order', { ids: this._ids(), op: 'back_of', ref: __ids(Shape)[0] }); }
  get Locked() { const ids = this._ids(); return ids.length > 0 && ids.every(id => __call('vg_info', { id: id }).locked); }
  set Locked(v) { __call('vg_props', { ids: this._ids(), locked: !!v }); }
  get Visible() { const ids = this._ids(); return ids.every(id => __call('vg_info', { id: id }).visible); }
  set Visible(v) { __call('vg_props', { ids: this._ids(), visible: !!v }); }
  get OverprintFill() { const ids = this._ids(); return ids.length > 0 && __call('vg_info', { id: ids[0] }).overprint_fill; }
  set OverprintFill(v) { __call('vg_props', { ids: this._ids(), overprint_fill: !!v }); }
  get OverprintOutline() { const ids = this._ids(); return ids.length > 0 && __call('vg_info', { id: ids[0] }).overprint_outline; }
  set OverprintOutline(v) { __call('vg_props', { ids: this._ids(), overprint_outline: !!v }); }
  AlignToShape(Type, Shape) { __align(this, Type, __call('vg_bounds', { ids: __ids(Shape) })); }
  AlignToPage(Type) { __align(this, Type, __pageBox()); }
  AlignToPageCenter(Type) { __align(this, Type || (cdrAlignHCenter | cdrAlignVCenter), __pageBox()); }
  AlignToPoint(Type, x, y) { __align(this, Type, { x0: __mm(x), x1: __mm(x), y0: __mm(y), y1: __mm(y) }); }
}
function __pageBox() {
  const p = __call('vg_page', { page: __call('vg_doc', {}).page });
  return { x0: 0, y0: 0, x1: p.w, y1: p.h };
}
function __align(geo, type, t) {
  const b = geo._b();
  let dx = 0, dy = 0;
  const h = type & 3, v = type & 12;
  if (h === cdrAlignLeft) dx = t.x0 - b.x0;
  else if (h === cdrAlignRight) dx = t.x1 - b.x1;
  else if (h === cdrAlignHCenter) dx = (t.x0 + t.x1) / 2 - (b.x0 + b.x1) / 2;
  if (v === cdrAlignTop) dy = t.y1 - b.y1;
  else if (v === cdrAlignBottom) dy = t.y0 - b.y0;
  else if (v === cdrAlignVCenter) dy = (t.y0 + t.y1) / 2 - (b.y0 + b.y1) / 2;
  if (dx || dy) __xf(geo._ids(), __M.move(dx, dy));
}

// ----- Shape --------------------------------------------------------------

function __typeOf(info) {
  switch (info.kind) {
    case 'rect': return cdrRectangleShape;
    case 'ellipse': return cdrEllipseShape;
    case 'polygon': return cdrPolygonShape;
    case 'path': return cdrCurveShape;
    case 'text': return cdrTextShape;
    case 'group': return cdrGroupShape;
    case 'bitmap': return cdrBitmapShape;
    case 'symbol': return cdrSymbolShape;
    case 'table': return cdrCustomShape;
    case 'clipframe': return __typeOf(__call('vg_info', { id: info.frame }));
    default: return cdrNoShape;
  }
}
class Shape extends __Geo {
  constructor(id) { super(); this.id = id; }
  _ids() { return [this.id]; }
  _info() { return __call('vg_info', { id: this.id }); }
  get Type() { return __typeOf(this._info()); }
  get Name() { return this._info().name; }
  set Name(n) { __call('set_name', { id: this.id, name: n === undefined || n === null ? '' : String(n) }); }
  get StaticID() { return this.id; }
  get Selected() { return __call('selection', {}).ids.includes(this.id); }
  set Selected(v) { if (v) this.AddToSelection(); else this.RemoveFromSelection(); }
  IsSame(Shape) { return Shape && Shape.id === this.id; }
  get IsValid() { return __call('vg_exists', { id: this.id }).yes; }
  get RotationAngle() { const a = this._info().rotation; return ((a % 360) + 360) % 360; }
  set RotationAngle(a) { this.Rotate(a - this.RotationAngle); }
  _rotCenter() { const c = __vg.rot.get(this.id); return c || this._center(); }
  get RotationCenterX() { return __un(this._rotCenter()[0]); }
  get RotationCenterY() { return __un(this._rotCenter()[1]); }
  set RotationCenterX(v) { __vg.rot.set(this.id, [__mm(v), this._rotCenter()[1]]); }
  set RotationCenterY(v) { __vg.rot.set(this.id, [this._rotCenter()[0], __mm(v)]); }
  Duplicate(OffsetX, OffsetY) { return new Shape(__call('vg_duplicate', { ids: [this.id], dx: __mm(OffsetX || 0), dy: __mm(OffsetY || 0) }).ids[0]); }
  Copy() { __call('vg_copy', { ids: [this.id] }); }
  Cut() { __call('vg_cut', { ids: [this.id] }); }
  Clone(OffsetX, OffsetY) { return this.Duplicate(OffsetX, OffsetY); }
  BreakApart() { __call('vg_break_apart', { id: this.id }); }
  BreakApartEx() { return new ShapeRange(__call('vg_break_apart', { id: this.id }).ids); }
  _bool(op, TargetShape, LeaveSource, LeaveTarget) {
    const id = __call('vg_boolean', { op: op, target: __ids(TargetShape)[0], others: [this.id],
      leave_source: !!LeaveSource, leave_target: !!LeaveTarget }).id;
    return id ? new Shape(id) : null;
  }
  Weld(TargetShape, LeaveSource, LeaveTarget) { return this._bool('weld', TargetShape, LeaveSource, LeaveTarget); }
  Trim(TargetShape, LeaveSource, LeaveTarget) { return this._bool('trim', TargetShape, LeaveSource, LeaveTarget); }
  Intersect(TargetShape, LeaveSource, LeaveTarget) { return this._bool('intersect', TargetShape, LeaveSource, LeaveTarget); }
  Ungroup() { __call('vg_ungroup', { id: this.id, all: false }); }
  UngroupEx() { return new ShapeRange(__call('vg_ungroup', { id: this.id, all: false }).ids); }
  UngroupAll() { __call('vg_ungroup', { id: this.id, all: true }); }
  UngroupAllEx() { return new ShapeRange(__call('vg_ungroup', { id: this.id, all: true }).ids); }
  get Shapes() { const id = this.id; return new Shapes(() => __call('vg_info', { id: id }).children); }
  get Layer() { const l = this._info().layer; return l ? new Layer(l) : null; }
  get Page() { return new Page(this._info().page); }
  get ParentGroup() {
    const p = this._info().parent;
    return p && __call('vg_info', { id: p }).kind === 'group' ? new Shape(p) : null;
  }
  get ClipFrame() {
    const info = this._info();
    if (info.kind !== 'clipframe') return null;
    const id = this.id;
    return { get Shapes() { return new Shapes(() => __call('vg_info', { id: id }).contents); },
      get Parent() { return new Shape(id); },
      // Editing the contents in place is a window mode; macros reach the
      // contents through Shapes either way.
      EnterEditMode() { }, LeaveEditMode() { } };
  }
  get ClipFrameParent() {
    const p = this._info().parent;
    if (!p) return null;
    const pi = __call('vg_info', { id: p });
    return pi.kind === 'clipframe' && pi.contents.includes(this.id) ? new Shape(p) : null;
  }
  get Curve() { return new __ShapeCurve(this.id); }
  get Text() { return this._info().kind === 'text' ? new __Text(this.id) : null; }
  get Rectangle() { return this._info().kind === 'rect' ? new __Rect(this.id) : null; }
  get Ellipse() { return this._info().kind === 'ellipse' ? new __Ellipse(this.id) : null; }
  get Polygon() { return this._info().kind === 'polygon' ? new __Polygon(this.id) : null; }
  get Bitmap() {
    if (this._info().kind !== 'bitmap') return null;
    const k = __call('vg_kind', { id: this.id });
    return { SizeWidth: k.width_px, SizeHeight: k.height_px };
  }
  get Effects() {
    const list = this._info().effects;
    return { Count: list.length, Item: (i) => ({ Type: list[i - 1], Index: i }),
      [Symbol.iterator]: () => __iter(list.map((t, i) => ({ Type: t, Index: i + 1 }))) };
  }
  get ObjectData() { return new __ObjectData(this.id); }
  get Properties() { return new __ObjectData(this.id); }
}

class __ObjectData {
  constructor(id) { this.id = id; }
  get _d() { return __call('vg_info', { id: this.id }).data; }
  get Count() { return this._d.length; }
  Item(IndexOrName) {
    const d = this._d, id = this.id;
    // The "Name" field is the object's name, as FindShape finds it (#4512).
    if (typeof IndexOrName === 'string' && IndexOrName.toLowerCase() === 'name') {
      const s = new Shape(id);
      return { Name: 'Name', get Value() { return s.Name; }, set Value(v) { s.Name = v; } };
    }
    const i = typeof IndexOrName === 'number' ? IndexOrName - 1 : d.findIndex(p => p[0] === IndexOrName);
    const name = i >= 0 && i < d.length ? d[i][0] : String(IndexOrName);
    return {
      Name: name,
      get Value() { const e = __call('vg_info', { id: id }).data.find(p => p[0] === name); return e ? e[1] : ''; },
      set Value(v) {
        const data = __call('vg_info', { id: id }).data;
        const e = data.find(p => p[0] === name);
        if (e) e[1] = String(v); else data.push([name, String(v)]);
        __call('vg_set_data', { id: id, data: data });
      },
    };
  }
  Get(Name) { return this.Item(Name).Value; }
  Set(Name, Value) { this.Item(Name).Value = Value; }
  [Symbol.iterator]() { return __iter(this._d.map(p => this.Item(p[0]))); }
}

// Rectangle, ellipse and polygon views.
class __Kind {
  constructor(id) { this.id = id; }
  get k() { return __call('vg_kind', { id: this.id }); }
  put(k) { __call('vg_set_kind', { id: this.id, kind: k }); }
}
class __Rect extends __Kind {
  _radii() { const k = this.k; return k.corners ? k.corners.radii.slice() : [k.radius, k.radius, k.radius, k.radius]; }
  _half() { const r = this.k.rect; return Math.min(Math.abs(r.x1 - r.x0), Math.abs(r.y1 - r.y0)) / 2 || 1; }
  _setRadius(i, mm) {
    const k = this.k;
    const radii = k.corners ? k.corners.radii.slice() : [k.radius, k.radius, k.radius, k.radius];
    if (i < 0) radii.fill(mm); else radii[i] = mm;
    if (radii.every(r => r === radii[0])) { k.radius = radii[0]; delete k.corners; }
    else { k.corners = { radii: radii, kind: 'round' }; k.radius = 0; }
    this.put(k);
  }
  // Roundness: percent of half the shorter side. Order: top left, top
  // right, bottom left, bottom right.
  get CornerUpperLeft() { return Math.round(this._radii()[0] / this._half() * 100); }
  get CornerUpperRight() { return Math.round(this._radii()[1] / this._half() * 100); }
  get CornerLowerLeft() { return Math.round(this._radii()[2] / this._half() * 100); }
  get CornerLowerRight() { return Math.round(this._radii()[3] / this._half() * 100); }
  set CornerUpperLeft(v) { this._setRadius(0, v / 100 * this._half()); }
  set CornerUpperRight(v) { this._setRadius(1, v / 100 * this._half()); }
  set CornerLowerLeft(v) { this._setRadius(2, v / 100 * this._half()); }
  set CornerLowerRight(v) { this._setRadius(3, v / 100 * this._half()); }
  get RadiusUpperLeft() { return __un(this._radii()[0]); }
  get RadiusUpperRight() { return __un(this._radii()[1]); }
  get RadiusLowerLeft() { return __un(this._radii()[2]); }
  get RadiusLowerRight() { return __un(this._radii()[3]); }
  set RadiusUpperLeft(v) { this._setRadius(0, __mm(v)); }
  set RadiusUpperRight(v) { this._setRadius(1, __mm(v)); }
  set RadiusLowerLeft(v) { this._setRadius(2, __mm(v)); }
  set RadiusLowerRight(v) { this._setRadius(3, __mm(v)); }
  SetRoundness(Roundness) { this._setRadius(-1, Roundness / 100 * this._half()); }
  SetRadius(Radius) { this._setRadius(-1, __mm(Radius)); }
  get Width() { const r = this.k.rect; return __un(Math.abs(r.x1 - r.x0)); }
  get Height() { const r = this.k.rect; return __un(Math.abs(r.y1 - r.y0)); }
}
class __Ellipse extends __Kind {
  get StartAngle() { const a = this.k.arc; return a ? a.start_deg : 0; }
  get EndAngle() { const a = this.k.arc; return a ? a.end_deg : 360; }
  set StartAngle(v) { const k = this.k; k.arc = Object.assign({ start_deg: 0, end_deg: 360, pie: false }, k.arc || {}, { start_deg: v }); this.put(k); }
  set EndAngle(v) { const k = this.k; k.arc = Object.assign({ start_deg: 0, end_deg: 360, pie: false }, k.arc || {}, { end_deg: v }); this.put(k); }
  get Type() { const a = this.k.arc; return a ? (a.pie ? 1 : 2) : 0; }
  get Pie() { const a = this.k.arc; return !!(a && a.pie); }
  get IsCircle() { const r = this.k.rect; return Math.abs(Math.abs(r.x1 - r.x0) - Math.abs(r.y1 - r.y0)) < 1e-6; }
}
class __Polygon extends __Kind {
  get Sides() { return this.k.points; }
  set Sides(v) { const k = this.k; k.points = Math.max(3, Math.round(v)); this.put(k); }
  get Type() { return this.k.sharpness > 0 ? 1 : 0; }
  get Sharpness() { return Math.round(this.k.sharpness * 100); }
  set Sharpness(v) { const k = this.k; k.sharpness = v / 100; this.put(k); }
}

// ----- Curves -------------------------------------------------------------

const __nodeType = { cusp: cdrCuspNode, smooth: cdrSmoothNode, symmetrical: cdrSymmetricalNode };
class __Node {
  constructor(id, index) { this.id = id; this.index = index; }
  get _n() { return __call('curve_nodes', { id: this.id }).nodes.find(n => n.index === this.index); }
  get PositionX() { return __un(this._n.x); }
  get PositionY() { return __un(this._n.y); }
  set PositionX(v) { this.SetPosition(v, this.PositionY); }
  set PositionY(v) { this.SetPosition(this.PositionX, v); }
  GetPosition() { return [this.PositionX, this.PositionY]; }
  SetPosition(PositionX, PositionY) { __call('node_move', { id: this.id, index: this.index, x: __mm(PositionX), y: __mm(PositionY) }); }
  Move(DeltaX, DeltaY) { __call('node_move', { id: this.id, index: this.index, dx: __mm(DeltaX || 0), dy: __mm(DeltaY || 0) }); }
  get Type() { return __nodeType[this._n.type]; }
  set Type(t) { __call('node_type', { id: this.id, index: this.index, type: ['cusp', 'smooth', 'symmetrical'][t] || 'cusp' }); }
  get IsEnding() { return this._n.ending; }
  get SubPathIndex() { return this._n.subpath + 1; }
  get Index() { const all = __call('curve_nodes', { id: this.id }).nodes; return all.findIndex(n => n.index === this.index) + 1; }
  Delete() { __call('node_delete', { id: this.id, index: this.index }); }
  BreakApart() { }
}
class __Nodes {
  constructor(id, sub) { this.id = id; this.sub = sub; }
  get _list() { const all = __call('curve_nodes', { id: this.id }).nodes; return this.sub === null ? all : all.filter(n => n.subpath === this.sub); }
  get Count() { return this._list.length; }
  Item(Index) { const n = this._list[Index - 1]; return n ? new __Node(this.id, n.index) : null; }
  get First() { return this.Item(1); }
  get Last() { return this.Item(this.Count); }
  All() { return this._list.map(n => new __Node(this.id, n.index)); }
  [Symbol.iterator]() { return __iter(this.All()); }
  forEach(f) { this.All().forEach(f); }
}
class __SubPath {
  constructor(id, i) { this.id = id; this.i = i; }
  get Nodes() { return new __Nodes(this.id, this.i); }
  get Closed() { return __call('curve_info', { id: this.id }).subpaths[this.i].closed; }
  get Index() { return this.i + 1; }
  get StartNode() { return this.Nodes.First; }
  get EndNode() { return this.Nodes.Last; }
  get Segments() { return __segments(this.id, this.i); }
  get Length() { let n = 0; for (const g of __call('curve_segments', { id: this.id }).segments) if (g.sub === this.i) n += g.length; return __un(n); }
}
// A segment between two nodes (#5176). `g` is its place among all the
// curve's segments (0-based), `index` its 1-based place in the collection
// it came from.
class __Segment {
  constructor(id, g, index) { this.id = id; this.g = g; this.Index = index; }
  get _s() { const s = __call('curve_segments', { id: this.id }).segments[this.g]; if (!s) throw new Error('the segment is gone'); return s; }
  get StartNode() { return new __Node(this.id, this._s.start); }
  get EndNode() { return new __Node(this.id, this._s.end); }
  get SubPath() { return new __SubPath(this.id, this._s.sub); }
  get Type() { return this._s.curve ? cdrCurveSegment : cdrLineSegment; }
  get Length() { return __un(this._s.length); }
  get StartingControlPointX() { return __un(this._s.p[2]); }
  get StartingControlPointY() { return __un(this._s.p[3]); }
  get EndingControlPointX() { return __un(this._s.p[4]); }
  get EndingControlPointY() { return __un(this._s.p[5]); }
  // x and y come back through the call (the compiled VBA puts them in
  // the variables it gave).
  GetPointPositionAt(x, y, Offset, OffsetType) {
    const gone = (v) => v === undefined || (typeof __v !== 'undefined' && v === __v.Missing);
    const kind = gone(OffsetType) ? cdrRelativeSegmentOffset : Number(OffsetType);
    const off = gone(Offset) ? (kind === cdrAbsoluteSegmentOffset ? 0 : 0.5) : (kind === cdrAbsoluteSegmentOffset ? __mm(Offset) : Number(Offset));
    const p = __call('segment_point', { id: this.id, seg: this.g, offset: off, kind: kind });
    return [__un(p.x), __un(p.y)];
  }
}
function __segments(id, sub) {
  const all = __call('curve_segments', { id: id }).segments;
  const segs = [];
  all.forEach((s, g) => { if (sub === null || s.sub === sub) segs.push(new __Segment(id, g, segs.length + 1)); });
  return { Count: segs.length, Item: (i) => segs[i - 1] || null, get First() { return segs[0] || null; },
    get Last() { return segs[segs.length - 1] || null; }, [Symbol.iterator]: () => __iter(segs) };
}
class __ShapeCurve {
  constructor(id) { this.id = id; }
  get Nodes() { return new __Nodes(this.id, null); }
  get SubPaths() {
    const id = this.id;
    const n = () => __call('curve_info', { id: id }).subpaths.length;
    return { get Count() { return n(); }, Item: (i) => (i >= 1 && i <= n() ? new __SubPath(id, i - 1) : null),
      [Symbol.iterator]: () => __iter(Array.from({ length: n() }, (_, i) => new __SubPath(id, i))) };
  }
  get Segments() { return __segments(this.id, null); }
  get Closed() { return __call('curve_info', { id: this.id }).subpaths.every(p => p.closed); }
  get Length() { return __un(__call('vg_length', { id: this.id }).length); }
}
// A curve built by a macro (CreateCurve) before it becomes a shape.
class __BuildSubPath {
  constructor(x, y) { this.p = ['M ' + __mm(x) + ' ' + __mm(y)]; this.Closed = false; }
  AppendLineSegment(x, y) { this.p.push('L ' + __mm(x) + ' ' + __mm(y)); }
  AppendCurveSegment2(x, y, StartingControlPointX, StartingControlPointY, EndingControlPointX, EndingControlPointY) {
    this.p.push('C ' + [StartingControlPointX, StartingControlPointY, EndingControlPointX, EndingControlPointY, x, y].map(__mm).join(' '));
  }
  _d() { return this.p.join(' ') + (this.Closed ? ' Z' : ''); }
}
class Curve {
  constructor() { this.subs = []; }
  CreateSubPath(x, y) { const s = new __BuildSubPath(x, y); this.subs.push(s); return s; }
  get SubPaths() { const subs = this.subs; return { Count: subs.length, Item: (i) => subs[i - 1] }; }
  get Closed() { return this.subs.length > 0 && this.subs.every(s => s.Closed); }
  set Closed(v) { this.subs.forEach(s => { s.Closed = !!v; }); }
  _d() { return this.subs.map(s => s._d()).join(' '); }
}

// ----- Text ---------------------------------------------------------------

const __align2cdr = { none: cdrNoAlignment, left: cdrLeftAlignment, right: cdrRightAlignment,
  center: cdrCenterAlignment, justify: cdrFullJustifyAlignment, force_justify: cdrForceJustifyAlignment };
const __cdr2align = ['none', 'left', 'right', 'center', 'justify', 'force_justify'];
class __Story {
  constructor(id) { this.id = id; }
  get k() { return __call('vg_kind', { id: this.id }); }
  put(k) { __call('vg_set_kind', { id: this.id, kind: k }); }
  _spans(f) { const k = this.k; k.spans.forEach(f); this.put(k); }
  get Text() { return this.k.spans.map(s => s.text).join(''); }
  set Text(t) { __call('set_text', { id: this.id, text: String(t) }); }
  get Font() { const s = this.k.spans[0]; return s ? s.font_family : ''; }
  set Font(f) { this._spans(s => { s.font_family = String(f); }); }
  get Size() { const s = this.k.spans[0]; return s ? s.size_pt : 0; }
  set Size(v) { this._spans(s => { s.size_pt = Number(v); }); }
  get Bold() { const s = this.k.spans[0]; return !!(s && s.bold); }
  set Bold(v) { this._spans(s => { s.bold = !!v; }); }
  get Italic() { const s = this.k.spans[0]; return !!(s && s.italic); }
  set Italic(v) { this._spans(s => { s.italic = !!v; }); }
  get Underline() { const s = this.k.spans[0]; return s && s.underline ? cdrSingleThinFontLine : cdrNoFontLine; }
  set Underline(v) { this._spans(s => { s.underline = !!v; }); }
  // The characters' background (#3518): a uniform colour, Nothing for
  // none.
  get BackgroundColor() { const s = this.k.spans[0]; const b = s && s.background; return b && b.fill === 'solid' ? new Color(__plain(b)) : null; }
  set BackgroundColor(c) { const b = c ? Object.assign({ fill: 'solid' }, c.v) : null; this._spans(s => { s.background = b; }); }
  ApplyNoBackground() { this.BackgroundColor = null; }
  get Alignment() { const a = __align2cdr[this.k.align]; return a === undefined ? cdrLeftAlignment : a; }
  set Alignment(v) { const k = this.k; k.align = __cdr2align[v] || 'left'; this.put(k); }
  get Length() { return this.Text.length; }
  get Characters() { const t = this.Text; return { Count: t.length }; }
  get Words() { const t = this.Text.split(/\s+/).filter(Boolean); return { Count: t.length }; }
}
class __Text {
  constructor(id) { this.id = id; }
  get Story() { return new __Story(this.id); }
  get Type() { return __call('vg_kind', { id: this.id }).frame ? cdrParagraphText : cdrArtisticText; }
  get IsArtisticText() { return this.Type === cdrArtisticText; }
  Replace(OldText, NewText, CaseSensitive) {
    const st = this.Story, t = st.Text;
    const esc = String(OldText).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const out = t.replace(new RegExp(esc, CaseSensitive ? 'g' : 'gi'), String(NewText));
    if (out !== t) st.Text = out;
    return out !== t;
  }
}

// ----- Collections and ranges ---------------------------------------------

function __itemOf(list, IndexOrName) {
  if (typeof IndexOrName === 'number') {
    const id = list[IndexOrName - 1];
    if (id === undefined) throw new Error('The index is out of range: ' + IndexOrName);
    return new Shape(id);
  }
  const id = list.find(i => __call('vg_info', { id: i }).name === String(IndexOrName));
  if (id === undefined) throw new Error('No object named ' + IndexOrName);
  return new Shape(id);
}
function __matches(id, Name, Type, query) {
  const info = __call('vg_info', { id: id });
  if (Name !== undefined && Name !== '' && info.name !== String(Name)) return false;
  if (Type !== undefined && Type !== 0 && Type !== cdrNoShape && __typeOf(info) !== Type) return false;
  if (query) return __query(info, query);
  return true;
}
const __typeNames = { rectangle: cdrRectangleShape, ellipse: cdrEllipseShape, curve: cdrCurveShape,
  polygon: cdrPolygonShape, bitmap: cdrBitmapShape, text: cdrTextShape, group: cdrGroupShape,
  symbol: cdrSymbolShape };
// Queries: comparisons of @name, @type, @fill.type and the layer's
// (@com.Layer.Name, .Master, .IsSpecialLayer), tests on their own
// (!@com.<clip frame>.IsNull, the suite's name for the clip frame being
// an alias), and the string
// tests StartsWith, EndsWith and Contains on them, joined by "and" /
// "or", e.g. "@name = 'Logo' and @type = 'rectangle'" or
// "@name.StartsWith('UNDERLAY_')".
function __queryValue(info, prop) {
  const yes = (b) => (b ? 'True' : 'False');
  let key = prop.toLowerCase().replace(/^com\./, '');
  const dot = key.indexOf('.');
  if (dot > 0 && __memberAliases.get(__nameHash(key.slice(0, dot))) === 'ClipFrame') key = 'clipframe' + key.slice(dot);
  switch (key) {
    case 'name': return info.name || '';
    // The object's layer, and whether it is a clip frame (#4512):
    // "@com.Layer.Master = 'False'", "!@com.ClipFrame.IsNull".
    case 'layer.name': return info.layer ? __call('vg_layer', { layer: info.layer }).name : '';
    case 'layer.master': return yes(info.layer && __call('vg_layer', { layer: info.layer }).master);
    case 'layer.isspeciallayer': return 'False';
    case 'clipframe.isnull': return yes(info.kind !== 'clipframe');
    case 'type': return Object.keys(__typeNames).find(k => __typeNames[k] === __typeOf(info)) || '';
    case 'fill.type': return { none: 'none', solid: 'uniform', fountain: 'fountain', pattern: 'pattern', texture: 'texture', mesh: 'mesh' }[info.fill.fill];
    default: return undefined;
  }
}
function __query(info, q) {
  return String(q).split(/\s+or\s+/i).some(part => part.split(/\s+and\s+/i).every(t => {
    let m = /^\s*@([\w.]+?)\.(StartsWith|EndsWith|Contains)\(\s*'([^']*)'\s*\)\s*$/i.exec(t);
    if (m) {
      const v = __queryValue(info, m[1]);
      if (v === undefined) return false;
      const s = String(v);
      switch (m[2].toLowerCase()) {
        case 'startswith': return s.startsWith(m[3]);
        case 'endswith': return s.endsWith(m[3]);
        default: return s.includes(m[3]);
      }
    }
    m = /^\s*(!?)\s*@([\w.]+)\s*$/.exec(t);
    if (m) {
      // A test on its own, "!" turning it round.
      const v = __queryValue(info, m[2]);
      if (v === undefined) return false;
      return (String(v).toLowerCase() === 'true') !== (m[1] === '!');
    }
    m = /^\s*@([\w.]+)\s*(=|<>|!=)\s*'([^']*)'\s*$/.exec(t);
    if (!m) return false;
    const v = __queryValue(info, m[1]);
    if (v === undefined) return false;
    const eq = String(v).toLowerCase() === m[3].toLowerCase();
    return m[2] === '=' ? eq : !eq;
  }));
}
function __find(rootIds, Name, Type, Recursive, Query) {
  const out = [];
  const walk = (list) => {
    for (const id of list) {
      if (__matches(id, Name, Type, Query)) out.push(id);
      if (Recursive) {
        const info = __call('vg_info', { id: id });
        // A clip frame is one object with its contents, as macros see it:
        // the shape that frames them is the clip frame itself, not one
        // more object inside (#4512).
        walk(info.children.concat(info.contents));
      }
    }
  };
  walk(rootIds);
  return out;
}
class ShapeRange extends __Geo {
  constructor(ids) { super(); this.ids = (ids || []).slice(); }
  _ids() { return this.ids.filter(id => __call('vg_exists', { id: id }).yes); }
  get Count() { return this.ids.length; }
  Item(IndexOrName) { return __itemOf(this.ids, IndexOrName); }
  get Shapes() { return new Shapes(() => this.ids); }
  // The same objects, as `Shapes.All` gives them (#4512).
  All() { return new ShapeRange(this._ids()); }
  get FirstShape() { return this.ids.length ? new Shape(this.ids[0]) : null; }
  get LastShape() { return this.ids.length ? new Shape(this.ids[this.ids.length - 1]) : null; }
  Add(Shape) { for (const id of __ids(Shape)) if (!this.ids.includes(id)) this.ids.push(id); return this.ids.length; }
  AddRange(ShapeRange) { this.Add(ShapeRange); }
  Remove(Index) { this.ids.splice(Index - 1, 1); }
  RemoveAll() { this.ids = []; }
  RemoveRange(ShapeRange) { const drop = __ids(ShapeRange); this.ids = this.ids.filter(i => !drop.includes(i)); }
  IndexOf(Shape) { return this.ids.indexOf(__ids(Shape)[0]) + 1; }
  Exists(Shape) { return this.ids.includes(__ids(Shape)[0]); }
  Range(IndexArray) { return new ShapeRange([].concat(IndexArray).map(i => this.ids[i - 1]).filter(i => i !== undefined)); }
  ReverseRange() { return new ShapeRange(this.ids.slice().reverse()); }
  Reverse() { this.ids.reverse(); }
  // Sort: "@shape1.Left < @shape2.Left" style expressions on Left, Right,
  // Top, Bottom, CenterX, CenterY, Width, Height and Name.
  Sort(CompareExpression, StartIndex, EndIndex) {
    const m = /@shape1\.(\w+)\s*([<>])\s*@shape2\.(\w+)/i.exec(String(CompareExpression || ''));
    const key = (m ? m[1] : 'Left').toLowerCase();
    const desc = m && m[2] === '>';
    const val = (id) => {
      if (key === 'name') return __call('vg_info', { id: id }).name;
      const b = __call('vg_bounds', { ids: [id] });
      return { left: b.x0, right: b.x1, top: b.y1, bottom: b.y0, centerx: (b.x0 + b.x1) / 2,
        centery: (b.y0 + b.y1) / 2, width: b.x1 - b.x0, height: b.y1 - b.y0 }[key] || 0;
    };
    const s = (StartIndex || 1) - 1, e = EndIndex || this.ids.length;
    const part = this.ids.slice(s, e).map(id => [val(id), id]);
    part.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0) * (desc ? -1 : 1));
    this.ids.splice(s, part.length, ...part.map(p => p[1]));
  }
  Group() { return new Shape(__call('vg_group', { ids: this._ids() }).id); }
  Combine() { return new Shape(__call('vg_combine', { ids: this._ids() }).id); }
  Ungroup() { this._ids().forEach(id => __call('vg_ungroup', { id: id, all: false })); }
  UngroupAll() { this._ids().forEach(id => __call('vg_ungroup', { id: id, all: true })); }
  UngroupAllEx() { const out = []; this._ids().forEach(id => out.push(...__call('vg_ungroup', { id: id, all: true }).ids)); return new ShapeRange(out); }
  UngroupEx() { const out = []; this._ids().forEach(id => out.push(...__call('vg_ungroup', { id: id, all: false }).ids)); return new ShapeRange(out); }
  BreakApart() { this.BreakApartEx(); }
  BreakApartEx() { const out = []; this._ids().forEach(id => out.push(...__call('vg_break_apart', { id: id }).ids)); if (out.length) __call('select', { ids: out, add: false }); return new ShapeRange(out); }
  Duplicate(OffsetX, OffsetY) { return new ShapeRange(__call('vg_duplicate', { ids: this._ids(), dx: __mm(OffsetX || 0), dy: __mm(OffsetY || 0) }).ids); }
  Copy() { __call('vg_copy', { ids: this._ids() }); }
  Cut() { __call('vg_cut', { ids: this._ids() }); }
  Clone(OffsetX, OffsetY) { return this.Duplicate(OffsetX, OffsetY); }
  FindShapes(Name, Type, Recursive, Query) { return new ShapeRange(__find(this._ids(), Name, Type, Recursive === undefined ? true : Recursive, Query)); }
  FindShape(Name, Type, StaticID, Recursive, Query) {
    if (StaticID) return this.ids.includes(StaticID) ? new Shape(StaticID) : null;
    const r = __find(this._ids(), Name, Type, Recursive === undefined ? true : Recursive, Query);
    return r.length ? new Shape(r[0]) : null;
  }
  // MethodH and MethodV take cdrAlignDistributeH / cdrAlignDistributeV:
  // 1 to 3 align (right or top, left or bottom, centre) to the last shape
  // of the range, the page edge or centre, or a point (AlignTo); 4 to 6
  // spread the same lines evenly and 7 makes the gaps equal, across the
  // range or the page or DistributeRect (DistributeArea).
  AlignAndDistribute(MethodH, MethodV, AlignTo, DistributeArea, UseOutline, TextAlignOrigin, PointX, PointY, DistributeRect) {
    const ids = this._ids();
    if (!ids.length) return;
    const to = AlignTo === undefined ? cdrAlignShapesToLastSelected : AlignTo;
    if ((MethodH || MethodV) && to === cdrAlignShapesToGrid) __no('ShapeRange.AlignAndDistribute', 'there is no grid to align to');
    const box = (id) => __call('vg_bounds', { ids: [id] });
    const pick = (b, m, lo, hi) => (m === 1 || m === 4 ? b[hi] : m === 2 || m === 5 ? b[lo] : (b[lo] + b[hi]) / 2);
    let area = null;
    if (DistributeArea === cdrDistributeToPage) area = __pageBox();
    else if (DistributeArea === cdrDistributeToRect && DistributeRect) {
      const r = DistributeRect;
      area = { x0: __mm(r.x), y0: __mm(r.y), x1: __mm(r.x + r.Width), y1: __mm(r.y + r.Height) };
    }
    const axis = (m, isX) => {
      if (!m) return;
      const lo = isX ? 'x0' : 'y0', hi = isX ? 'x1' : 'y1';
      const move = (id, d) => { if (d) __xf([id], isX ? __M.move(d, 0) : __M.move(0, d)); };
      if (m <= 3) {
        let target;
        if (to === cdrAlignShapesToEdgeOfPage) target = pick(__pageBox(), m, lo, hi);
        else if (to === cdrAlignShapesToCenterOfPage) { const p = __pageBox(); target = (p[lo] + p[hi]) / 2; }
        else if (to === cdrAlignShapesToPoint) target = __mm(isX ? PointX : PointY);
        else { if (ids.length < 2) return; target = pick(box(ids[ids.length - 1]), m, lo, hi); }
        for (const id of ids) move(id, target - pick(box(id), m, lo, hi));
        return;
      }
      if (ids.length < 2) return;
      const items = ids.map(id => [id, box(id)]);
      if (m === 7) {
        items.sort((a, b) => a[1][lo] - b[1][lo]);
        const total = items.reduce((t, it) => t + it[1][hi] - it[1][lo], 0);
        const from = area ? area[lo] : items[0][1][lo];
        const to2 = area ? area[hi] : Math.max(...items.map(it => it[1][hi]));
        const gap = (to2 - from - total) / (items.length - 1);
        let at = from;
        for (const [id, b] of items) { move(id, at - b[lo]); at += b[hi] - b[lo] + gap; }
        return;
      }
      items.sort((a, b) => pick(a[1], m, lo, hi) - pick(b[1], m, lo, hi));
      const b0 = items[0][1], bn = items[items.length - 1][1];
      const first = area ? area[lo] + pick(b0, m, lo, hi) - b0[lo] : pick(b0, m, lo, hi);
      const last = area ? area[hi] - (bn[hi] - pick(bn, m, lo, hi)) : pick(bn, m, lo, hi);
      items.forEach(([id, b], i) => move(id, first + (last - first) * i / (items.length - 1) - pick(b, m, lo, hi)));
    };
    axis(MethodH, true);
    axis(MethodV, false);
  }
  DistributeHorizontally() { this.AlignAndDistribute(cdrAlignDistributeHDistributeCenter, cdrAlignDistributeVNone); }
  DistributeVertically() { this.AlignAndDistribute(cdrAlignDistributeHNone, cdrAlignDistributeVDistributeCenter); }
  [Symbol.iterator]() { return __iter(this.ids.map(id => new Shape(id))); }
  forEach(f) { this.ids.map(id => new Shape(id)).forEach(f); }
}
// A live collection of shapes (a layer's, a page's, a group's).
class Shapes {
  constructor(source, count) { this.src = source; this.count = count; }
  get _list() { return this.src(); }
  get Count() { return this.count ? this.count() : this._list.length; }
  Item(IndexOrName) { return __itemOf(this._list, IndexOrName); }
  All() { return new ShapeRange(this._list); }
  Range(IndexArray) { const l = this._list; return new ShapeRange([].concat(IndexArray).map(i => l[i - 1]).filter(i => i !== undefined)); }
  AllExcluding(IndexArray) { const drop = [].concat(IndexArray); return new ShapeRange(this._list.filter((_, i) => !drop.includes(i + 1))); }
  FindShapes(Name, Type, Recursive, Query) { return new ShapeRange(__find(this._list, Name, Type, Recursive === undefined ? true : Recursive, Query)); }
  FindShape(Name, Type, StaticID, Recursive, Query) {
    if (StaticID) return __call('vg_exists', { id: StaticID }).yes ? new Shape(StaticID) : null;
    const r = __find(this._list, Name, Type, Recursive === undefined ? true : Recursive, Query);
    return r.length ? new Shape(r[0]) : null;
  }
  [Symbol.iterator]() { return __iter(this._list.map(id => new Shape(id))); }
  forEach(f) { this._list.map(id => new Shape(id)).forEach(f); }
}
// The selection as one object (ActiveSelection, Document.Selection()).
class SelectionShape extends __Geo {
  _ids() { return __call('selection', {}).ids; }
  get Type() { return cdrSelectionShape; }
  get Shapes() { return new Shapes(() => __call('selection', {}).ids); }
  get Name() { return ''; }
  Duplicate(OffsetX, OffsetY) { return new ShapeRange(__call('vg_duplicate', { ids: this._ids(), dx: __mm(OffsetX || 0), dy: __mm(OffsetY || 0) }).ids); }
  Copy() { __call('vg_copy', { ids: this._ids() }); }
  Cut() { __call('vg_cut', { ids: this._ids() }); }
  Group() { return new Shape(__call('vg_group', { ids: this._ids() }).id); }
  Combine() { return new Shape(__call('vg_combine', { ids: this._ids() }).id); }
  UngroupAll() { this._ids().forEach(id => __call('vg_ungroup', { id: id, all: true })); }
  UngroupAllEx() { const out = []; this._ids().forEach(id => out.push(...__call('vg_ungroup', { id: id, all: true }).ids)); return new ShapeRange(out); }
  UngroupEx() { const out = []; this._ids().forEach(id => out.push(...__call('vg_ungroup', { id: id, all: false }).ids)); return new ShapeRange(out); }
  Ungroup() { this._ids().forEach(id => __call('vg_ungroup', { id: id, all: false })); }
}

// ----- Layers, pages, documents --------------------------------------------

function __stroke() { return __defaultStroke(); }
class Layer {
  constructor(id) { this.id = id; }
  get _l() { return __call('vg_layer', { layer: this.id }); }
  get Shapes() { const id = this.id; return new Shapes(() => __call('shapes', { layer: id }).ids); }
  get Name() { return this._l.name; }
  set Name(n) { __call('set_layer_name', { layer: this.id, name: String(n) }); }
  get Visible() { return this._l.visible; }
  set Visible(v) { __call('set_layer_visible', { layer: this.id, visible: !!v }); }
  get Printable() { return this._l.printable; }
  set Printable(v) { __call('vg_layer_set', { layer: this.id, printable: !!v }); }
  get Editable() { return !this._l.locked; }
  set Editable(v) { __call('vg_layer_set', { layer: this.id, locked: !v }); }
  get Master() { return this._l.master; }
  get IsSpecialLayer() { return this._l.master; }
  get Page() { return new Page(this._l.page); }
  get Index() { const p = __call('vg_page', { page: this._l.page }); return p.layers.indexOf(this.id) + 1; }
  Activate() { __call('activate_layer', { layer: this.id }); }
  Delete() { __call('vg_delete_layer', { layer: this.id }); }
  MoveAbove(Layer) { __call('vg_layer_move', { layer: this.id, other: Layer.id, above: true }); }
  MoveBelow(Layer) { __call('vg_layer_move', { layer: this.id, other: Layer.id, above: false }); }
  _add(kind, fill, stroke) {
    const a = { layer: this.id, kind: kind };
    if (fill !== undefined) a.fill = fill;
    if (stroke !== undefined) a.stroke = stroke;
    return new Shape(__call('vg_add_shape', a).id);
  }
  _rect(x0, y0, x1, y1) {
    const r = { x0: Math.min(x0, x1), y0: Math.min(y0, y1), x1: Math.max(x0, x1), y1: Math.max(y0, y1) };
    return r;
  }
  CreateRectangle(Left, Top, Right, Bottom, CornerUL, CornerUR, CornerLR, CornerLL) {
    const r = this._rect(__mm(Left), __mm(Bottom), __mm(Right), __mm(Top));
    const s = this._add({ type: 'rect', rect: r, radius: 0 }, { fill: 'none' }, __stroke());
    if (CornerUL || CornerUR || CornerLR || CornerLL) {
      const v = s.Rectangle;
      if (CornerUL === CornerUR && CornerUR === CornerLR && CornerLR === CornerLL) v.SetRoundness(CornerUL);
      else { v.CornerUpperLeft = CornerUL || 0; v.CornerUpperRight = CornerUR || 0; v.CornerLowerRight = CornerLR || 0; v.CornerLowerLeft = CornerLL || 0; }
    }
    return s;
  }
  CreateRectangle2(x, y, Width, Height, RadiusUL, RadiusUR, RadiusLR, RadiusLL) {
    const s = this.CreateRectangle(x, y + Height, x + Width, y);
    if (RadiusUL || RadiusUR || RadiusLR || RadiusLL) {
      const v = s.Rectangle;
      v.RadiusUpperLeft = RadiusUL || 0; v.RadiusUpperRight = RadiusUR || 0;
      v.RadiusLowerRight = RadiusLR || 0; v.RadiusLowerLeft = RadiusLL || 0;
    }
    return s;
  }
  CreateRectangleRect(Rect) { return this.CreateRectangle2(Rect.x, Rect.y, Rect.Width, Rect.Height); }
  _ellipse(r, StartAngle, EndAngle, Pie) {
    const arc = (StartAngle !== undefined && EndAngle !== undefined && StartAngle !== EndAngle)
      ? { start_deg: StartAngle, end_deg: EndAngle, pie: !!Pie } : null;
    return this._add({ type: 'ellipse', rect: r, arc: arc }, { fill: 'none' }, __stroke());
  }
  CreateEllipse(Left, Top, Right, Bottom, StartAngle, EndAngle, Pie) {
    return this._ellipse(this._rect(__mm(Left), __mm(Bottom), __mm(Right), __mm(Top)), StartAngle, EndAngle, Pie);
  }
  CreateEllipse2(CenterX, CenterY, Radius1, Radius2, StartAngle, EndAngle, Pie) {
    const cx = __mm(CenterX), cy = __mm(CenterY), r1 = __mm(Radius1), r2 = Radius2 ? __mm(Radius2) : r1;
    return this._ellipse(this._rect(cx - r1, cy - r2, cx + r1, cy + r2), StartAngle, EndAngle, Pie);
  }
  CreatePolygon(Left, Top, Right, Bottom, Sides, SubPaths, Complexity, Star, StarComplexity, Sharpness) {
    const r = this._rect(__mm(Left), __mm(Bottom), __mm(Right), __mm(Top));
    const sharp = Star ? (Sharpness === undefined ? 0.5 : Sharpness / 100) : 0;
    return this._add({ type: 'polygon', rect: r, points: Math.max(3, Sides || 5), sharpness: sharp }, { fill: 'none' }, __stroke());
  }
  CreatePolygon2(CenterX, CenterY, Radius, Sides) {
    return this.CreatePolygon(CenterX - Radius, CenterY + Radius, CenterX + Radius, CenterY - Radius, Sides);
  }
  CreateCurve(Source) {
    const d = Source && typeof Source._d === 'function' ? Source._d() : '';
    const s = new Shape(__call('create_path', { layer: this.id, d: d }).id);
    __call('vg_set_stroke', { ids: [s.id], stroke: __stroke() });
    return s;
  }
  CreateLineSegment(StartX, StartY, EndX, EndY) {
    return new Shape(__call('create_curve', { layer: this.id, points: [[__mm(StartX), __mm(StartY)], [__mm(EndX), __mm(EndY)]], closed: false }).id);
  }
  // Dimensions (#2348): live, in the Dimension tool's style. A point is
  // a snap point or shape (PositionX/PositionY), {x, y} or [x, y], in
  // document units. The dimension line passes through (TextX, TextY);
  // without it, 10 mm off the measured points.
  CreateLinearDimension(Type, Point1, Point2, TextCentered, TextX, TextY) {
    const a = __pt(Point1), b = __pt(Point2);
    const kind = Type === 0 ? 'horizontal' : Type === 1 ? 'vertical' : 'parallel';
    let t;
    if (TextX !== undefined && TextY !== undefined) t = [__mm(TextX), __mm(TextY)];
    else if (kind === 'horizontal') t = [(a[0] + b[0]) / 2, Math.max(a[1], b[1]) + 10];
    else if (kind === 'vertical') t = [Math.max(a[0], b[0]) + 10, (a[1] + b[1]) / 2];
    else {
      const dx = b[0] - a[0], dy = b[1] - a[1], l = Math.hypot(dx, dy) || 1;
      t = [(a[0] + b[0]) / 2 - dy / l * 10, (a[1] + b[1]) / 2 + dx / l * 10];
    }
    return new Shape(__call('create_dimension', { layer: this.id, kind: kind, x1: a[0], y1: a[1], x2: b[0], y2: b[1], tx: t[0], ty: t[1] }).id);
  }
  // The same with the points as numbers, as the Scripts panel names
  // them (#3517): the dimension line passes through (TextX, TextY).
  CreateHorizontalDimension(x1, y1, x2, y2, TextX, TextY) { return this.CreateLinearDimension(0, [x1, y1], [x2, y2], true, TextX, TextY); }
  CreateVerticalDimension(x1, y1, x2, y2, TextX, TextY) { return this.CreateLinearDimension(1, [x1, y1], [x2, y2], true, TextX, TextY); }
  CreateParallelDimension(x1, y1, x2, y2, TextX, TextY) { return this.CreateLinearDimension(2, [x1, y1], [x2, y2], true, TextX, TextY); }
  // The angle at Center from Point1 to Point2, its arc through (TextX,
  // TextY) (else at three quarters of the shorter arm).
  CreateAngularDimension(Center, Point1, Point2, TextX, TextY) {
    const c = __pt(Center), a = __pt(Point1), b = __pt(Point2);
    let t;
    if (TextX !== undefined && TextY !== undefined) t = [__mm(TextX), __mm(TextY)];
    else {
      const r = 0.75 * Math.min(Math.hypot(a[0] - c[0], a[1] - c[1]), Math.hypot(b[0] - c[0], b[1] - c[1]));
      const ang = (Math.atan2(a[1] - c[1], a[0] - c[0]) + Math.atan2(b[1] - c[1], b[0] - c[0])) / 2;
      t = [c[0] + r * Math.cos(ang), c[1] + r * Math.sin(ang)];
    }
    return new Shape(__call('create_dimension', { layer: this.id, kind: 'angular', cx: c[0], cy: c[1], x1: a[0], y1: a[1], x2: b[0], y2: b[1], tx: t[0], ty: t[1] }).id);
  }
  CreateCurveSegment(StartX, StartY, EndX, EndY, StartingControlPointLength, StartingControlPointAngle, EndingControlPointLength, EndingControlPointAngle) {
    const sx = __mm(StartX), sy = __mm(StartY), ex = __mm(EndX), ey = __mm(EndY);
    const pol = (x, y, len, ang) => [x + __mm(len || 0) * Math.cos((ang || 0) * Math.PI / 180), y + __mm(len || 0) * Math.sin((ang || 0) * Math.PI / 180)];
    const c1 = pol(sx, sy, StartingControlPointLength, StartingControlPointAngle);
    const c2 = pol(ex, ey, EndingControlPointLength, EndingControlPointAngle);
    const s = new Shape(__call('create_path', { layer: this.id, d: 'M ' + sx + ' ' + sy + ' C ' + [c1[0], c1[1], c2[0], c2[1], ex, ey].join(' ') }).id);
    __call('vg_set_stroke', { ids: [s.id], stroke: __stroke() });
    return s;
  }
  CreateArtisticText(Left, Bottom, Text, LanguageID, CharSet, Font, Size, Bold, Italic, Underline, Alignment) {
    const s = new Shape(__call('create_text', { layer: this.id, x: __mm(Left), y: __mm(Bottom), text: String(Text === undefined ? '' : Text), font: Font || '', size: Size || 24, frame: null }).id);
    const st = s.Text.Story;
    if (Bold) st.Bold = true;
    if (Italic) st.Italic = true;
    if (Underline) st.Underline = Underline;
    if (Alignment) st.Alignment = Alignment;
    return s;
  }
  CreateParagraphText(Left, Top, Right, Bottom, Text, LanguageID, CharSet, Font, Size, Bold, Italic, Underline, Alignment) {
    const x0 = Math.min(__mm(Left), __mm(Right)), y0 = Math.min(__mm(Top), __mm(Bottom));
    const w = Math.abs(__mm(Right) - __mm(Left)), h = Math.abs(__mm(Top) - __mm(Bottom));
    const s = new Shape(__call('create_text', { layer: this.id, x: x0, y: y0, text: String(Text === undefined ? '' : Text), font: Font || '', size: Size || 12, frame: [w, h] }).id);
    const st = s.Text.Story;
    if (Bold) st.Bold = true;
    if (Italic) st.Italic = true;
    if (Underline) st.Underline = Underline;
    if (Alignment) st.Alignment = Alignment;
    return s;
  }
  Import(FileName) { return new Shape(__call('import_bitmap', { layer: this.id, path: String(FileName) }).id); }
  ImportBitmap(FileName) { return this.Import(FileName); }
  CreateBitmap(FileName) { return this.Import(FileName); }
  Paste() { return new ShapeRange(__call('vg_paste', { layer: this.id }).ids); }
  PasteEx() { return this.Paste(); }
  // Finding objects on the layer by name, type or query (#4512).
  FindShapes(Name, Type, Recursive, Query) { return this.Shapes.FindShapes(Name, Type, Recursive, Query); }
  FindShape(Name, Type, StaticID, Recursive, Query) { return this.Shapes.FindShape(Name, Type, StaticID, Recursive, Query); }
}
class Layers {
  constructor(page) { this.page = page; }
  get _list() { return __call('vg_page', { page: this.page }).layers; }
  get Count() { return this._list.length; }
  Item(IndexOrName) {
    const l = this._list;
    if (typeof IndexOrName === 'number') { if (!l[IndexOrName - 1]) throw new Error('The index is out of range: ' + IndexOrName); return new Layer(l[IndexOrName - 1]); }
    const name = String(IndexOrName);
    // A page's layers include the master page's, as macros find them
    // there by name (#4512); the same name in another case next.
    const all = l.concat(__call('vg_page', { page: this.page }).master.filter(i => !l.includes(i)));
    const names = all.map(i => __call('vg_layer', { layer: i }).name);
    let k = names.indexOf(name);
    if (k < 0) k = names.findIndex(n => n.toLowerCase() === name.toLowerCase());
    if (k < 0) throw new Error('No layer named ' + IndexOrName);
    return new Layer(all[k]);
  }
  Find(LayerName) { try { return this.Item(String(LayerName)); } catch (e) { return null; } }
  [Symbol.iterator]() { return __iter(this._list.map(id => new Layer(id))); }
  forEach(f) { this._list.map(id => new Layer(id)).forEach(f); }
}
class Page {
  constructor(id) { this.id = id; }
  get _p() { return __call('vg_page', { page: this.id }); }
  get Layers() { return new Layers(this.id); }
  get AllLayers() { const p = this._p; const ids = p.layers.concat(p.master); return { Count: ids.length, Item: (i) => new Layer(ids[i - 1]), [Symbol.iterator]: () => __iter(ids.map(i => new Layer(i))) }; }
  get Shapes() { const id = this.id; return new Shapes(() => __call('page_shapes', { page: id }).ids, () => __call('page_shape_count', { page: id }).count); }
  get SelectableShapes() {
    const id = this.id;
    return new Shapes(() => __call('vg_page', { page: id }).layers
      .filter(l => { const i = __call('vg_layer', { layer: l }); return i.visible && !i.locked; })
      .flatMap(l => __call('shapes', { layer: l }).ids));
  }
  get ActiveLayer() { return new Layer(__call('active_layer', { page: this.id }).id); }
  get Name() { return this._p.name; }
  set Name(n) { __call('vg_rename_page', { page: this.id, name: String(n) }); }
  get Index() { return this._p.index; }
  // The page after or before this one, Nothing at the end (#4512).
  get Next() { const l = __call('vg_doc', {}).pages; const i = l.indexOf(this.id); return i >= 0 && i + 1 < l.length ? new Page(l[i + 1]) : null; }
  get Previous() { const l = __call('vg_doc', {}).pages; const i = l.indexOf(this.id); return i > 0 ? new Page(l[i - 1]) : null; }
  get SizeWidth() { return __un(this._p.w); }
  get SizeHeight() { return __un(this._p.h); }
  set SizeWidth(v) { __call('set_page_size', { page: this.id, w: __mm(v), h: this._p.h }); }
  set SizeHeight(v) { __call('set_page_size', { page: this.id, w: this._p.w, h: __mm(v) }); }
  SetSize(Width, Height) { __call('set_page_size', { page: this.id, w: __mm(Width), h: __mm(Height) }); }
  GetSize() { return [this.SizeWidth, this.SizeHeight]; }
  // The paper by name ("A4", "Letter"), "" for a size of its own; set,
  // the page takes that paper's size in its orientation (#1255).
  get Paper() { return this._p.paper || ''; }
  set Paper(name) {
    const s = __call('vg_paper_size', { name: String(name) });
    if (s.w === undefined) throw new Error('No paper is called ' + name);
    const p = this._p;
    const land = p.w > p.h;
    __call('set_page_size', { page: this.id, w: land ? s.h : s.w, h: land ? s.w : s.h });
  }
  get Orientation() { const p = this._p; return p.w > p.h ? cdrLandscape : cdrPortrait; }
  set Orientation(v) {
    const p = this._p;
    if ((v === cdrLandscape) !== (p.w > p.h)) __call('set_page_size', { page: this.id, w: p.h, h: p.w });
  }
  get LeftX() { return 0; }
  get BottomY() { return 0; }
  get RightX() { return this.SizeWidth; }
  get TopY() { return this.SizeHeight; }
  get CenterX() { return this.SizeWidth / 2; }
  get CenterY() { return this.SizeHeight / 2; }
  Activate() { __call('activate_page', { page: this.id }); }
  Delete() { __call('vg_delete_page', { page: this.id }); }
  CreateLayer(LayerName) { return new Layer(__call('create_layer', { page: this.id, name: String(LayerName || 'Layer') }).id); }
  FindShapes(Name, Type, Recursive, Query) { return this.Shapes.FindShapes(Name, Type, Recursive, Query); }
  FindShape(Name, Type, StaticID, Recursive, Query) { return this.Shapes.FindShape(Name, Type, StaticID, Recursive, Query); }
  // The page cut to what is drawn on it, as the property bar's Autofit
  // Page does: the page takes the drawing's size and the drawing its
  // bottom-left corner (#4512). A page with nothing on it stays.
  Autofit() {
    const ids = __call('page_shapes', { page: this.id }).ids;
    if (!ids.length) return;
    const b = __call('vg_bounds', { ids: ids });
    if (!(b.x1 - b.x0 > 0.1 && b.y1 - b.y0 > 0.1)) return;
    __call('set_page_size', { page: this.id, w: b.x1 - b.x0, h: b.y1 - b.y0 });
    if (b.x0 || b.y0) __xf(ids, __M.move(-b.x0, -b.y0));
  }
}
class Pages {
  get _list() { return __call('vg_doc', {}).pages; }
  get Count() { return this._list.length; }
  Item(Index) { const id = this._list[Index - 1]; if (id === undefined) throw new Error('The index is out of range: ' + Index); return new Page(id); }
  get First() { return this.Item(1); }
  get Last() { return this.Item(this.Count); }
  [Symbol.iterator]() { return __iter(this._list.map(id => new Page(id))); }
  forEach(f) { this._list.map(id => new Page(id)).forEach(f); }
}
// An export waiting for Finish (ExportBitmap / ExportEx).
class ExportFilter {
  constructor(args) { this.args = args; }
  // The filter's settings a macro sets before Finish: Version picks the
  // classic AI file (8 and older) or the newer one.
  Finish() { __call('vg_export', Object.assign({ version: Number(this.Version) || 0 }, this.args)); }
  get HasDialog() { return false; }
  ShowDialog() { return true; }
  Reset() { }
}
// The page class under a second name, for methods whose argument is
// named Page as the macros' named arguments need (#2165).
const __PageClass = Page;
class Document {
  get _d() { return __call('vg_doc', {}); }
  get Name() { const d = this._d; return d.file ? d.file.split(/[\\/]/).pop() : d.title; }
  set Name(v) { __call('vg_set_title', { title: String(v) }); }
  // A copy of the drawing in a tab of its own, where the macro goes on
  // (#4512); the copy is the active document from then on.
  Duplicate() {
    if (typeof __dupdoc !== 'function') return __no('Document.Duplicate', 'a script cannot open another drawing');
    __dupdoc();
    return new Document();
  }
  get Title() { return this._d.title; }
  get FileName() { const f = this._d.file; return f ? f.split(/[\\/]/).pop() : ''; }
  get FilePath() { const f = this._d.file; return f ? f.slice(0, f.length - f.split(/[\\/]/).pop().length) : ''; }
  get FullFileName() { return this._d.file || ''; }
  get Dirty() { return this._d.changed; }
  set Dirty(v) { }
  get Unit() { return __vg.unit; }
  set Unit(v) { if (__mmPer[v] === undefined) throw new Error('Unknown unit ' + v); __vg.unit = v; }
  get ReferencePoint() { return __vg.ref; }
  set ReferencePoint(v) { __vg.ref = v; }
  get Resolution() { return this._d.dpi || 300; }
  get Pages() { return new Pages(); }
  get Data() { return new __DocData(); }
  get Properties() { return new __DocData(); }
  get PageCount() { return this._d.pages.length; }
  get ActivePage() { return new Page(this._d.page); }
  get ActiveLayer() { return this.ActivePage.ActiveLayer; }
  get ActiveShape() { const s = __call('selection', {}).ids; return s.length ? new Shape(s[0]) : null; }
  Selection() { return new SelectionShape(); }
  SelectionRange() { return new ShapeRange(__call('selection', {}).ids); }
  get SelectableShapes() { return this.ActivePage.SelectableShapes; }
  ClearSelection() { __call('select', { ids: [], add: false }); }
  SelectAll() { __call('select_all', {}); }
  BeginCommandGroup(CommandName) { __vg.groupDepth++; }
  EndCommandGroup() { if (__vg.groupDepth > 0) __vg.groupDepth--; }
  Undo() { throw new Error('Undo is not available while a macro runs: its changes are one step'); }
  Redo() { throw new Error('Redo is not available while a macro runs'); }
  AddPages(NumberOfPages) { const ids = __call('vg_insert_pages', { count: NumberOfPages || 1 }).ids; return new Page(ids[0]); }
  AddPagesEx(NumberOfPages, Width, Height) {
    const p = this.AddPages(NumberOfPages);
    for (const id of __call('vg_doc', {}).pages.slice(-(NumberOfPages || 1))) __call('set_page_size', { page: id, w: __mm(Width), h: __mm(Height) });
    return p;
  }
  InsertPages(NumberOfPages, BeforePage, Page) {
    const at = (Page || 1) - (BeforePage ? 1 : 0);
    const ids = __call('vg_insert_pages', { count: NumberOfPages || 1, at: Math.max(0, at) }).ids;
    return new __PageClass(ids[0]);
  }
  // InsertPages with the new pages' size (#2165).
  InsertPagesEx(NumberOfPages, BeforePage, Page, Width, Height) {
    const at = (Page || 1) - (BeforePage ? 1 : 0);
    const ids = __call('vg_insert_pages', { count: NumberOfPages || 1, at: Math.max(0, at) }).ids;
    for (const id of ids) __call('set_page_size', { page: id, w: __mm(Width), h: __mm(Height) });
    return new __PageClass(ids[0]);
  }
  // Undo logging of shapes a macro made itself: they are already part
  // of the macro's one undo step (#2165).
  LogCreateShapeRange(Range) { return Range; }
  LogCreateShape(Shape) { return Shape; }
  CreateCurve() { return new Curve(); }
  CreateShapeRangeFromArray(...shapes) { return new ShapeRange(shapes.flatMap(__ids)); }
  Save() { const f = this._d.file; if (!f) throw new Error('The drawing has no file yet: use SaveAs'); __call('vg_save', { path: f }); }
  SaveAs(FileName) { __call('vg_save', { path: String(FileName) }); }
  _range(Range) {
    const d = this._d;
    if (Range === cdrAllPages) return d.pages;
    return [d.page];
  }
  Export(FileName, Filter, Range, Options, PaletteOptions) {
    const fmt = __filterExt[Filter] || '';
    __call('vg_export', { path: String(FileName), format: fmt, page: this._d.page, selection: Range === cdrSelection });
  }
  ExportEx(FileName, Filter, Range, Options, PaletteOptions) {
    return new ExportFilter({ path: String(FileName), format: __filterExt[Filter] || '', page: this._d.page, selection: Range === cdrSelection });
  }
  ExportBitmap(FileName, Filter, Range, ImageType, Width, Height, ResolutionX, ResolutionY,
    AntiAliasingType, Dithered, Transparent, UseColorProfile, MaintainLayers, Compression, PaletteOptions, ExportArea) {
    return new ExportFilter({ path: String(FileName), format: __filterExt[Filter] || '', page: this._d.page,
      w: Width || 0, h: Height || 0, dpi: ResolutionX || 0 });
  }
  PublishToPDF(FileName) {
    const r = (__vg.pdf && __vg.pdf.range) || pdfWholeDocument;
    __call('vg_export', { path: String(FileName), format: 'pdf', current_page: r === pdfCurrentPage });
  }
}

// ----- Application and globals --------------------------------------------

class __Documents {
  get Count() { return 1; }
  Item(Index) { if (Index !== 1 && Index !== undefined) throw new Error('Only the active drawing is available to a macro'); return new Document(); }
  [Symbol.iterator]() { return __iter([new Document()]); }
}
class __Window {
  get ActiveView() { return new __View(); }
  Refresh() { }
  Activate() { }
}
const __dashes = [[], [4, 2], [1, 1], [6, 2, 1, 2]];
function __styleOf(i) {
  const d = __dashes[Number(i) || 0];
  if (d === undefined) throw new Error('The index is out of range: ' + i);
  return { _dash: d, Index: Number(i) || 0, DashCount: d.length / 2, get Enhanced() { return false; } };
}
const __outlineStyles = Object.assign(function (Index) { return __styleOf(Index); },
  { get Count() { return __dashes.length; }, Item: (Index) => __styleOf(Index) });
const __arrowHeads = Object.assign(function (Index) { return null; },
  { get Count() { return 1; }, Item: (Index) => null });
// Application.FontList: a collection of family names, from 1, that
// For Each walks.
function __fontList() {
  const names = __call('vg_fonts', {}).families;
  const list = function (Index) { return list.Item(Index); };
  list.Count = names.length;
  list.Item = function (Index) {
    const i = Number(Index);
    if (!(i >= 1 && i <= names.length)) throw new Error('The index is out of range: ' + Index);
    return names[i - 1];
  };
  list[Symbol.iterator] = function () { return names[Symbol.iterator](); };
  return list;
}
const Application = {
  get ActiveDocument() { return new Document(); },
  get ActivePage() { return new Document().ActivePage; },
  get ActiveLayer() { return new Document().ActiveLayer; },
  get ActiveSelection() { return new SelectionShape(); },
  get ActiveSelectionRange() { return new ShapeRange(__call('selection', {}).ids); },
  get ActiveShape() { return new Document().ActiveShape; },
  // The layer new objects go on; there is no virtual layer apart (#2165).
  get ActiveVirtualLayer() { return new Document().ActiveLayer; },
  get ActiveWindow() { return new __Window(); },
  // Zoom To Fit, Zoom To Page, Zoom To Selection and Copy Visible Area,
  // as the program's own scripts call them (#4020).
  ZoomToFit() { new __View().ToFitAllObjects(); },
  ZoomToPage() { new __View().ToFitPage(); },
  ZoomToSelection() { new __View().ToFitSelection(); },
  CopyVisibleArea() { new __View().CopyVisibleArea(); },
  // The installed font families, by name (#2165).
  get FontList() { return __fontList(); },
  get Documents() { return new __Documents(); },
  get Version() { return '27.0'; },
  get VersionMajor() { return 27; },
  get VersionMinor() { return 0; },
  get Name() { return 'TraceDraw'; },
  get Visible() { return true; },
  get Optimization() { return __vg.optimization; },
  set Optimization(v) { __vg.optimization = !!v; },
  get EventsEnabled() { return __vg.events; },
  set EventsEnabled(v) { __vg.events = !!v; },
  Refresh() { },
  CreateColor(ColorString) { return ColorString ? __parseColor(ColorString) : new Color(); },
  CreateRGBColor(Red, Green, Blue) { const c = new Color(); c.RGBAssign(Red, Green, Blue); return c; },
  CreateCMYKColor(Cyan, Magenta, Yellow, Black) { const c = new Color(); c.CMYKAssign(Cyan, Magenta, Yellow, Black); return c; },
  CreateGrayColor(GrayValue) { const c = new Color(); c.GrayAssign(GrayValue); return c; },
  CreateHSBColor(Hue, Saturation, Brightness) { const c = new Color(); c.HSBAssign(Hue, Saturation, Brightness); return c; },
  CreateShapeRange() { return new ShapeRange([]); },
  // The outline styles by number, 0 the solid line, then the dashes the
  // Outline Pen dialog offers, in outline widths (#1255).
  get OutlineStyles() { return __outlineStyles; },
  // Arrowheads by number; 0 (the only one kept) is none.
  get ArrowHeads() { return __arrowHeads; },
  CreateCurve(Document) { return new Curve(); },
  CreateDocument() { throw new Error('A macro works on the active drawing only'); },
  OpenDocument(FileName) { throw new Error('A macro works on the active drawing only'); },
};
// Application members are globals in macros too.
for (const name of Object.getOwnPropertyNames(Application)) {
  const d = Object.getOwnPropertyDescriptor(Application, name);
  if (d.get || d.set) {
    Object.defineProperty(globalThis, name, { get: d.get, set: d.set, configurable: true });
  } else {
    globalThis[name] = d.value;
  }
}


// ----- Members published macros use ---------------------------------------

function __no(member, why) {
  throw new Error(member + ' is not available in TraceDraw' + (why ? ': ' + why : ''));
}
function __def(cls, name, get, set) {
  Object.defineProperty(cls.prototype, name, { get: get, set: set, configurable: true });
}

// Application.Status: the progress shows in the status line.
const __status = {
  text: '', progress: 0, active: false,
  _show() { __call('vg_status', { text: this.active ? (this.text + ' ' + Math.round(this.progress) + '%').trim() : this.text }); },
  BeginProgress(Text, CanAbort) { this.text = String(Text || ''); this.progress = 0; this.active = true; this._show(); },
  get Progress() { return this.progress; },
  set Progress(v) { this.progress = Math.max(0, Math.min(100, Number(v) || 0)); this._show(); },
  EndProgress() { this.active = false; this.text = ''; this._show(); },
  SetMainText(Text) { this.text = String(Text || ''); this._show(); },
  get Aborted() { return false; },
};
const __corelScript = { RedrawScreen() { } };
const __profiles = () => __call('vg_doc', {}).profiles;
function __colorContext() {
  return {
    get RGBColorProfile() { return { Name: __profiles()[0] }; },
    get CMYKColorProfile() { return { Name: __profiles()[1] }; },
    get GrayscaleColorProfile() { return { Name: __profiles()[2] }; },
  };
}
const __colorManager = {
  get DefaultColorContext() { return __colorContext(); },
  engine: 1,
  get ColorEngine() { return this.engine; },
  set ColorEngine(v) { this.engine = v; },
};
Object.defineProperty(Application, 'Status', { get() { return __status; }, configurable: true });
Object.defineProperty(Application, 'CorelScript', { get() { return __corelScript; }, configurable: true });
Object.defineProperty(Application, 'ColorManager', { get() { return __colorManager; }, configurable: true });
Object.defineProperty(Application, 'FrameWork', { get() { return __no('Application.FrameWork', 'dockers and commands of other programs'); }, configurable: true });
// Application.VBE (#5175): the running macro's own project, enough to
// add, change and remove modules and forms from code. What it changes is
// sent to the app (`vbe_put`) and kept in the project, so a form made
// this way shows with `Show` in later runs. The app starts the run with
// the project in `__vbe_src`.
function __vbeRaise(n, what) {
  if (typeof __v !== 'undefined' && __v.raise) __v.raise(n, what);
  throw new Error(what);
}
const __vbeKinds = { std: 1, class: 2, form: 3, doc: 100 };
const __vbeLetters = { 1: 'Module', 2: 'Class', 3: 'UserForm' };
class __VbeCode {
  constructor(c) { this._c = c; }
  get _lines() { return this._c.m.code === '' ? [] : this._c.m.code.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n'); }
  _put(lines) { this._c.m.code = lines.length ? lines.join('\r\n') + '\r\n' : ''; this._c.m.edited = true; this._c.p._send(); }
  get CountOfLines() { return this._lines.length; }
  get CountOfDeclarationLines() {
    const l = this._lines; let n = 0;
    for (let i = 0; i < l.length; i++) { if (/^\s*((Public|Private|Friend|Static)\s+)*(Sub|Function|Property)\b/i.test(l[i])) break; n = i + 1; }
    return n;
  }
  get Name() { return this._c.Name; }
  get Parent() { return this._c; }
  Lines(StartLine, Count) { return this._lines.slice(StartLine - 1, StartLine - 1 + Count).join('\r\n'); }
  AddFromString(String_) { const l = this._lines; this._put(l.concat(String(String_ === undefined ? '' : String_).replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n'))); }
  InsertLines(Line, String_) { const l = this._lines; l.splice(Math.max(0, Line - 1), 0, ...String(String_).replace(/\r\n?/g, '\n').split('\n')); this._put(l); }
  DeleteLines(StartLine, Count) { const l = this._lines; l.splice(StartLine - 1, Count === undefined ? 1 : Count); this._put(l); }
  ReplaceLine(Line, String_) { const l = this._lines; if (Line >= 1 && Line <= l.length) { l[Line - 1] = String(String_); this._put(l); } }
  AddFromFile() { __no('CodeModule.AddFromFile', 'add the module with Tools > Macros instead'); }
}
// A control on a form being designed from code.
class __VbeControl {
  constructor(d, c) { this._d = d; this._x = c; }
  _set(k, v) { this._x[k] = v; this._x.dirty = true; this._d._send(); }
  get Name() { return this._x.name; }
  set Name(v) { this._set('name', String(v)); }
  get Left() { return this._x.left; } set Left(v) { this._set('left', Number(v)); }
  get Top() { return this._x.top; } set Top(v) { this._set('top', Number(v)); }
  get Width() { return this._x.width; } set Width(v) { this._set('width', Number(v)); }
  get Height() { return this._x.height; } set Height(v) { this._set('height', Number(v)); }
  get Caption() { return this._x.caption; } set Caption(v) { this._set('caption', String(v)); }
  get Text() { return this._x.value; } set Text(v) { this._set('value', String(v)); }
  get Value() { return this._x.value; } set Value(v) { this._set('value', String(v)); }
  get ControlTipText() { return this._x.tip || ''; } set ControlTipText(v) { this._set('tip', String(v)); }
  get Tag() { return this._x.tag || ''; } set Tag(v) { this._set('tag', String(v)); }
  get Enabled() { return this._x.enabled !== false; } set Enabled(v) { this._set('enabled', !!v); }
  get Visible() { return this._x.visible !== false; } set Visible(v) { this._set('visible', !!v); }
  get Default() { return !!this._x.default; } set Default(v) { this._set('default', !!v); }
  get Cancel() { return !!this._x.cancel; } set Cancel(v) { this._set('cancel', !!v); }
  get MultiLine() { return !!this._x.multiline; } set MultiLine(v) { this._set('multiline', !!v); }
  get WordWrap() { return !!this._x.word_wrap; } set WordWrap(v) { this._set('word_wrap', !!v); }
  get Style() { return this._x.list_style || 0; } set Style(v) { this._set('list_style', Number(v)); }
  get GroupName() { return this._x.group_name || ''; } set GroupName(v) { this._set('group_name', String(v)); }
  get Object() { return this; }
  // The designer's list for a combo or list box is set at run time; these
  // keep the items written into the form.
  AddItem(Item) { const l = (this._x.items || []).slice(); l.push(String(Item)); this._set('items', l); }
  Clear() { this._set('items', []); }
  // Font: a view whose changes go into the control.
  get Font() {
    const c = this;
    const f = () => c._x.font || { name: 'Tahoma', size: 8, bold: false, italic: false };
    const put = (k, v) => { const n = Object.assign({}, f()); n[k] = v; c._set('font', n); };
    return { get Name() { return f().name; }, set Name(v) { put('name', String(v)); },
      get Size() { return f().size; }, set Size(v) { put('size', Number(v)); },
      get Bold() { return f().bold; }, set Bold(v) { put('bold', !!v); },
      get Italic() { return f().italic; }, set Italic(v) { put('italic', !!v); } };
  }
}
class __VbeControls {
  constructor(d) { this._d = d; }
  get _l() { return this._d._f.controls; }
  get Count() { return this._l.length; }
  _find(Index) {
    if (typeof Index === 'number' || (typeof Index === 'object' && Index !== null && typeof Index.valueOf() === 'number')) return this._l[Number(Index) - 1];
    const n = String(Index).toLowerCase();
    return this._l.find(c => c.name.toLowerCase() === n);
  }
  Item(Index) { const c = this._find(Index); if (!c) __vbeRaise(9, 'no control ' + Index); return new __VbeControl(this._d, c); }
  Add(bstrProgID, Name, Visible) {
    const kind = String(bstrProgID).replace(/^(Forms|MSForms)\./i, '').replace(/\.\d+$/, '');
    let name = Name === undefined || Name === '' ? '' : String(Name);
    if (!name) { let i = 1; while (this._find(kind + i)) i++; name = kind + i; }
    if (this._find(name)) __vbeRaise(-2147024809, 'There is already a control named ' + name);
    const c = { name: name, kind: kind, left: 0, top: 0, width: 72, height: 18, caption: '', value: '', isnew: true, dirty: true,
      visible: Visible === undefined ? true : !!Visible };
    if (/^label$|^commandbutton$|^checkbox$|^optionbutton$|^togglebutton$|^frame$/i.test(kind)) c.caption = name;
    this._l.push(c);
    this._d._send();
    return new __VbeControl(this._d, c);
  }
  Remove(Index) { const c = this._find(Index); if (!c) __vbeRaise(9, 'no control ' + Index); this._l.splice(this._l.indexOf(c), 1); this._d._send(); }
  [Symbol.iterator]() { return __iter(this._l.map(c => new __VbeControl(this._d, c))); }
}
// A form's designer: its size, caption and controls.
class __VbeDesigner {
  constructor(c) { this._c = c; }
  get _f() { return this._c.m.form; }
  _send() { this._f.edited = true; this._c.p._send(); }
  get Controls() { return new __VbeControls(this); }
  get Caption() { return this._f.caption; } set Caption(v) { this._f.caption = String(v); this._send(); }
  get Width() { return this._f.width; } set Width(v) { this._f.width = Number(v); this._send(); }
  get Height() { return this._f.height; } set Height(v) { this._f.height = Number(v); this._send(); }
  get InsideWidth() { return this._f.width; } get InsideHeight() { return this._f.height; }
  get Name() { return this._c.Name; }
}
class __VbeComponent {
  constructor(p, m) { this.p = p; this.m = m; }
  get Name() { return this.m.name; }
  set Name(v) {
    const n = String(v);
    if (this.p.m.modules.some(x => x !== this.m && x.name.toLowerCase() === n.toLowerCase())) __vbeRaise(-2147024809, 'There is already a module named ' + n);
    this.m.name = n; this.m.edited = true; this.p._send();
  }
  get Type() { return __vbeKinds[this.m.kind] || 1; }
  get CodeModule() { return new __VbeCode(this); }
  get Designer() { return this.m.kind === 'form' ? new __VbeDesigner(this) : null; }
  get HasOpenDesigner() { return false; }
  get Collection() { return this.p.VBComponents; }
  // comp.Properties("Caption") = "x": the form's own properties.
  get Properties() {
    const c = this;
    const map = { caption: 'Caption', width: 'Width', height: 'Height', name: 'Name' };
    const prop = (k) => {
      const key = map[String(k).toLowerCase()];
      return { Name: key || String(k),
        get Value() { if (key === 'Name') return c.Name; const d = c.Designer; return d && key ? d[key] : undefined; },
        set Value(v) { if (key === 'Name') { c.Name = v; return; } const d = c.Designer; if (d && key) d[key] = v; } };
    };
    return { Item: (k) => prop(k), get Count() { return 4; }, __setItem: (args, v) => { prop(args[0]).Value = v; } };
  }
  Activate() { }
  Export() { __no('VBComponent.Export', 'export modules with Tools > Macros instead'); }
}
class __VbeComponents {
  constructor(p) { this.p = p; }
  get Count() { return this.p.m.modules.length; }
  get Parent() { return this.p; }
  _find(Index) {
    const l = this.p.m.modules;
    if (typeof Index === 'number' || (typeof Index === 'object' && Index !== null && typeof Index.valueOf() === 'number')) return l[Number(Index) - 1];
    const n = String(Index).toLowerCase();
    return l.find(m => m.name.toLowerCase() === n);
  }
  Item(Index) { const m = this._find(Index); if (!m) __vbeRaise(9, 'Subscript out of range'); return new __VbeComponent(this.p, m); }
  Add(ComponentType) {
    const t = Number(ComponentType);
    const kind = t === 2 ? 'class' : t === 3 ? 'form' : t === 1 ? 'std' : null;
    if (!kind) __vbeRaise(5, 'Invalid procedure call or argument');
    const base = __vbeLetters[t];
    let i = 1; while (this._find(base + i)) i++;
    const m = { name: base + i, kind: kind, code: '', isnew: true, edited: true };
    if (kind === 'form') m.form = { caption: base + i, width: 240, height: 180, controls: [], edited: true };
    this.p.m.modules.push(m);
    this.p._send();
    return new __VbeComponent(this.p, m);
  }
  Remove(VBComponent) {
    const m = VBComponent instanceof __VbeComponent ? VBComponent.m : this._find(VBComponent);
    const l = this.p.m.modules, i = l.indexOf(m);
    if (i < 0) __vbeRaise(9, 'Subscript out of range');
    l.splice(i, 1);
    this.p._send();
  }
  Import() { __no('VBComponents.Import', 'add module files with Tools > Macros instead'); }
  [Symbol.iterator]() { return __iter(this.p.m.modules.map(m => new __VbeComponent(this.p, m))); }
}
class __VbeProject {
  constructor(m) { this.m = m; }
  get Name() { return this.m.name; }
  get Description() { return ''; }
  get Protection() { return 0; }
  get Mode() { return 0; }
  get VBComponents() { return new __VbeComponents(this); }
  get References() { return { Count: 0, Item: () => __vbeRaise(9, 'Subscript out of range'), [Symbol.iterator]: () => __iter([]) }; }
  _send() {
    __call('vbe_put', { project: { modules: this.m.modules.map(m => ({ name: m.name, orig: m.orig === undefined ? null : m.orig,
      kind: m.kind, code: m.code, edited: !!m.edited, form: m.form || null })) } });
  }
}
let __vbeProject = null;
const __VBE = {
  get _p() {
    if (!__vbeProject) {
      const src = typeof __vbe_src === 'object' && __vbe_src ? __vbe_src : null;
      if (!src) __no('Application.VBE', 'only a macro run from a macro project can reach its project');
      src.modules.forEach(m => { m.orig = m.name; });
      __vbeProject = new __VbeProject(src);
    }
    return __vbeProject;
  },
  get VBProjects() { const p = this._p; return { Count: 1, Item: (i) => (i === 1 || String(i).toLowerCase() === p.Name.toLowerCase() ? p : __vbeRaise(9, 'Subscript out of range')), [Symbol.iterator]: () => __iter([p]) }; },
  get ActiveVBProject() { return this._p; },
  get Version() { return '7.01'; },
  get MainWindow() { return { Visible: false }; },
  get Windows() { return { Count: 0, [Symbol.iterator]: () => __iter([]) }; },
  get CodePanes() { return { Count: 0, [Symbol.iterator]: () => __iter([]) }; },
};
Object.defineProperty(Application, 'VBE', { get() { return __VBE; }, configurable: true });
Object.defineProperty(Application, 'UILanguage', { get() { return cdrEnglishUS; }, configurable: true });
Application.CreateStructCreateOptions = function () { return { Units: cdrMillimeter, PageWidth: 210, PageHeight: 297, Resolution: 300 }; };
Application.CreateDocumentEx = function () { return __no('Application.CreateDocumentEx', 'a macro works on the active drawing'); };
for (const name of ['Status', 'CorelScript', 'ColorManager', 'FrameWork', 'VBE', 'UILanguage']) {
  const d = Object.getOwnPropertyDescriptor(Application, name);
  Object.defineProperty(globalThis, name, { get: d.get, configurable: true });
}
globalThis.CreateStructCreateOptions = Application.CreateStructCreateOptions;
globalThis.CreateDocumentEx = Application.CreateDocumentEx;

// The view.
const __unitOf = { Inches: cdrInch, Millimeters: cdrMillimeter, Centimeters: cdrCentimeter,
  Meters: cdrMeter, Picas: cdrPica, Points: cdrPoint, Pixels: cdrPixel, Ciceros: cdrCicero,
  Didots: cdrDidots, Feet: cdrFoot, Yards: cdrYard, Miles: cdrMile, Kilometers: cdrKilometer };
class __View {
  get OriginX() { return __un(__call('vg_doc', {}).view[0]); }
  get OriginY() { return __un(__call('vg_doc', {}).view[1]); }
  get Zoom() { return 100; }
  set Zoom(v) { }
  // The view type: overprints are simulated in the enhanced view with
  // overprints, as View > Simulate Overprints shows them.
  get Type() { return __call('vg_doc', {}).simulate_overprints ? cdrEnhancedViewWithOverprints : cdrEnhancedView; }
  set Type(v) { __call('vg_view', { simulate_overprints: v === cdrEnhancedViewWithOverprints }); }
  SetViewPoint() { }
  SetViewArea() { }
  // Zoom To Page, Zoom To Selection and Zoom To Fit (#4020).
  ToFitPage() { __call('view_step', { step: 'fit_page' }); }
  ToFitSelection() { __call('view_step', { step: 'fit_selection' }); }
  ToFitAllObjects() { __call('view_step', { step: 'fit_all' }); }
  // Edit > Copy Visible Area: the window's view on the clipboard.
  CopyVisibleArea() { __call('view_step', { step: 'copy_visible_area' }); }
  Activate() { }
}
__def(__Window, 'ActiveView', function () { return new __View(); });

// Document: settings, selection, master page, rulers, views, profiles.
const __settingsStack = [];
__def(Document, 'PreserveSelection', function () { return __vg.preserve !== false; }, function (v) { __vg.preserve = !!v; });
Document.prototype.SaveSettings = function () { __settingsStack.push({ unit: __vg.unit, ref: __vg.ref, preserve: __vg.preserve }); };
Document.prototype.RestoreSettings = function () {
  const s = __settingsStack.pop();
  if (s) { __vg.unit = s.unit; __vg.ref = s.ref; __vg.preserve = s.preserve; }
};
__def(Document, 'MasterPage', function () { return new Page(0); });
__def(Document, 'Rulers', function () {
  const u = __unitOf[__call('vg_doc', {}).units] || cdrMillimeter;
  return { HUnits: u, VUnits: u };
});
__def(Document, 'Views', function () { const v = new __View(); return { Count: 1, Item: () => v, [Symbol.iterator]: () => __iter([v]) }; });
__def(Document, 'ColorContext', function () { return __colorContext(); });
Document.prototype.GetUserClick = function () { return __no('Document.GetUserClick', 'macros cannot wait for clicks'); };
Document.prototype.GetUserArea = function () { return __no('Document.GetUserArea', 'macros cannot wait for clicks'); };

// Page: unlocking, guides.
Page.prototype.UnlockAllShapes = function () { __call('vg_unlock_all', { page: this.id }); };
__def(Page, 'Guides', function () {
  const page = this.id;
  const list = () => __call('vg_guides', { page: page }).guides;
  return { get Count() { return list().length; }, Item: (i) => new __GuideShape(page, i - 1),
    [Symbol.iterator]: () => __iter(list().map((_, i) => new __GuideShape(page, i))) };
});

// Layers: the guides and grid are not layers here.
__def(Layer, 'IsGuidesLayer', function () { return false; });
__def(Layer, 'IsGridLayer', function () { return false; });
__def(Layer, 'IsDesktopLayer', function () { return false; });
Layer.prototype.CreateGuide = function (x1, y1, x2, y2) {
  const ax = __mm(x1), ay = __mm(y1), bx = __mm(x2), by = __mm(y2);
  const angle = Math.atan2(by - ay, bx - ax) * 180 / Math.PI;
  const page = this._l.page;
  return new __GuideShape(page, __call('vg_add_guide', { page: page, x: ax, y: ay, angle: angle }).index);
};
Layer.prototype.CreateGuideAngle = function (x, y, Angle) {
  const page = this._l.page;
  return new __GuideShape(page, __call('vg_add_guide', { page: page, x: __mm(x), y: __mm(y), angle: Angle || 0 }).index);
};
class __Guide {
  constructor(page, index) { this.page = page; this.index = index; }
  get _g() { return __call('vg_guides', { page: this.page }).guides[this.index]; }
  get Angle() { return this._g.angle; }
  set Angle(a) { const g = this._g; this.SetPointAndAngle(__un(g.x), __un(g.y), a); }
  get PointX() { return __un(this._g.x); }
  get PointY() { return __un(this._g.y); }
  GetPointAndAngle() { const g = this._g; return [__un(g.x), __un(g.y), g.angle]; }
  SetPointAndAngle(x, y, Angle) { __call('vg_set_guide', { page: this.page, index: this.index, x: __mm(x), y: __mm(y), angle: Angle }); }
}
class __GuideShape {
  constructor(page, index) { this.page = page; this.index = index; }
  get Type() { return cdrGuidelineShape; }
  get Guide() { return new __Guide(this.page, this.index); }
  get Name() { return 'Guideline'; }
}

// Shape: what it can wear, conversion to a bitmap, effects.
const __noFill = ['group', 'bitmap', 'symbol', 'table'];
__def(Shape, 'CanHaveFill', function () { return !__noFill.includes(this._info().kind); });
__def(Shape, 'CanHaveOutline', function () { return !__noFill.includes(this._info().kind); });
const __imageMode = { 0: 'bw', 1: 'paletted', 2: 'gray', 3: 'paletted', 4: 'rgb', 5: 'cmyk' };
function __toBitmap(ids, ImageType, Dithered, Transparent, Resolution, AntiAliasing, UseColorProfile, AlwaysOverprintBlack) {
  return new Shape(__call('vg_to_bitmap', { ids: ids, mode: __imageMode[ImageType] || 'rgb',
    dithered: !!Dithered, transparent: !!Transparent, dpi: Resolution || 300,
    anti_alias: AntiAliasing === undefined ? true : AntiAliasing !== cdrNoAntiAliasing,
    overprint: !!AlwaysOverprintBlack }).id);
}
for (const cls of [Shape, ShapeRange, SelectionShape]) {
  cls.prototype.ConvertToBitmapEx = function (Mode, Dithered, Transparent, Resolution, AntiAliasing, UseColorProfile, AlwaysOverprintBlack, OverprintBlackLimit) {
    return __toBitmap(this._ids(), Mode, Dithered, Transparent, Resolution, AntiAliasing, UseColorProfile, AlwaysOverprintBlack);
  };
  cls.prototype.ConvertToBitmap = function (BitDepth, Grayscale, Dithered, TransparentBG, Resolution, AntiAliasing) {
    return __toBitmap(this._ids(), Grayscale ? cdrGrayscaleImage : cdrRGBColorImage, Dithered, TransparentBG, Resolution, AntiAliasing);
  };
}
const __effectType = { blend: cdrBlend, extrude: cdrExtrude, envelope: cdrEnvelope, distort: cdrDistortion,
  contour: cdrContour, lens: cdrLens, perspective: cdrPerspective, bevel: cdrCustomEffect,
  shadow: cdrDropShadow, textonpath: cdrTextOnPath };
class __Effect {
  constructor(id, e) { this.id = id; this.e = e; }
  get Type() { const t = __effectType[this.e.kind]; return t === undefined ? cdrCustomEffect : t; }
  get DropShadow() {
    if (this.e.kind !== 'shadow') return null;
    const e = this.e;
    return {
      get MergeMode() { return cdrMergeNormal; },
      set MergeMode(v) { if (v !== cdrMergeNormal) __no('DropShadow.MergeMode', 'shadows are drawn in normal mode'); },
      get Color() { return new Color(e.color); },
      get Opacity() { return Math.round(e.opacity * 100); },
      get Feather() { return e.blur; },
      get OffsetX() { return __un(e.dx); },
      get OffsetY() { return __un(e.dy); },
    };
  }
  Separate() { return new ShapeRange(__call('vg_separate', { id: this.id }).ids); }
  Clear() {
    if (this.e.kind === 'shadow') { __call('vg_clear_shadow', { id: this.id }); return; }
    if (this.e.index !== undefined) __call('remove_effects', { id: this.id, index: this.e.index });
  }
}
__def(Shape, 'Effects', function () {
  const id = this.id;
  const list = __call('vg_effects', { id: id }).effects.map(e => new __Effect(id, e));
  return { Count: list.length, Item: (i) => list[i - 1], [Symbol.iterator]: () => __iter(list) };
});
Shape.prototype.Separate = function () { return new ShapeRange(__call('vg_separate', { id: this.id }).ids); };

// Fill: fountain colours, textures.
class __FountainColor {
  constructor(owner, i) { this.o = owner; this.i = i; }
  get Position() { return Math.round(this.o._f.stops[this.i].pos * 100); }
  get Color() {
    const o = this.o, i = this.i;
    return new Color(o._f.stops[i].color, (nv) => { const f = o._f; f.stops[i].color = nv; o._put(f); });
  }
}
class __Fountain {
  constructor(fill) { this.fill = fill; }
  get _f() { const f = this.fill._f; if (f.fill !== 'fountain') __no('Fill.Fountain', 'the fill is not a fountain'); return f; }
  _put(f) { this.fill._put(f); }
  get Type() { return { linear: cdrLinearFountainFill, radial: cdrRadialFountainFill, conical: cdrConicalFountainFill, square: cdrSquareFountainFill }[this._f.kind] || cdrLinearFountainFill; }
  get Angle() { return this._f.angle; }
  set Angle(v) { const f = this._f; f.angle = Number(v); this._put(f); }
  get StartColor() { return this.Colors.Item(1).Color; }
  get EndColor() { const c = this.Colors; return c.Item(c.Count).Color; }
  get Steps() { return 0; }
  set Steps(v) { __no('Fill.Fountain.Steps', 'fountains are drawn smooth'); }
  get Colors() {
    const n = this._f.stops.length, me = this;
    const list = () => Array.from({ length: n }, (_, i) => new __FountainColor(me, i));
    return { Count: n, Item: (i) => new __FountainColor(me, i - 1), [Symbol.iterator]: () => __iter(list()) };
  }
}
__def(Fill, 'Fountain', function () { return new __Fountain(this); });
__def(Fill, 'Texture', function () {
  return { get Resolution() { return __no('Fill.Texture.Resolution', 'textures are drawn at the output resolution'); } };
});

// Outline: scaling with the object, miter limit.
__def(Outline, 'ScaleWithShape', function () { const s = this._s; return !!(s && s.scale_with_object); },
  function (v) { const s = this._s || __defaultStroke(); s.scale_with_object = !!v; this._put(s); });
// The renderer's miter ratio of 4, as the angle below which corners are
// beveled.
__def(Outline, 'MiterLimit', function () { return 28.955; },
  function (v) { if (Math.abs(v - 28.955) > 0.01) __no('Outline.MiterLimit', 'the miter limit is fixed'); });

// Transparency: uniform from the object's opacity, the others from a
// transparency effect's mask.
__def(Transparency, 'Type', function () {
  const ids = this.o._ids();
  if (!ids.length) return cdrNoTransparency;
  const mask = __call('vg_info', { id: ids[0] }).transparency_mask;
  if (mask) {
    return { fountain: cdrFountainTransparency, pattern: cdrPatternTransparency,
      texture: cdrTextureTransparency }[mask] || cdrUniformTransparency;
  }
  return this.Uniform > 0 ? cdrUniformTransparency : cdrNoTransparency;
});
__def(Transparency, 'Fountain', function () {
  return { get Steps() { return 0; }, set Steps(v) { __no('Transparency.Fountain.Steps', 'fountains are drawn smooth'); } };
});

// Color: tints of spot colours.
__def(Color, 'Tint', function () { return this.v.model === 'spot' ? Math.round(this.v.tint * 100) : 100; },
  function (v) { if (this.v.model === 'spot') { const n = Object.assign({}, this.v, { tint: v / 100 }); this._set(n); } else __no('Color.Tint', 'only spot colours have a tint'); });

// Bitmaps.
const __modeType = { bw: cdrBlackAndWhiteImage, gray: cdrGrayscaleImage, paletted: cdrPalettedImage,
  rgb: cdrRGBColorImage, cmyk: cdrCMYKColorImage };
class __Bitmap {
  constructor(id) { this.id = id; }
  get _b() { return __call('vg_bitmap', { id: this.id }); }
  get SizeWidth() { return this._b.w; }
  get SizeHeight() { return this._b.h; }
  get ResolutionX() { const b = this._b; return Math.round(b.w / (b.width_mm / 25.4)); }
  get ResolutionY() { const b = this._b; return Math.round(b.h / (b.height_mm / 25.4)); }
  get Mode() { return __modeType[this._b.mode]; }
  get Transparent() { return this._b.transparent; }
  get ExternallyLinked() { return false; }
  get CropEnvelopeModified() { return false; }
  get Watermarked() { return false; }
  ResolveLink() { }
  Crop() { }
  ConvertTo(Mode) { __call('vg_bitmap_mode', { id: this.id, mode: __imageMode[Mode] || 'rgb' }); }
  // Resample(Width, Height, AntiAlias, ResolutionX, ResolutionY): pixel
  // sizes, or the resolutions at the bitmap's present size.
  Resample(Width, Height, AntiAlias, ResolutionX, ResolutionY) {
    const b = this._b;
    let w = Width || 0, h = Height || 0;
    if (!w && ResolutionX) w = b.width_mm / 25.4 * ResolutionX;
    if (!h && (ResolutionY || ResolutionX)) h = b.height_mm / 25.4 * (ResolutionY || ResolutionX);
    if (!w) w = b.w;
    if (!h) h = b.h;
    __call('vg_bitmap_resample', { id: this.id, w: w, h: h, anti_alias: AntiAlias === undefined ? true : !!AntiAlias });
  }
  ApplyBitmapEffect() { return __no('Bitmap.ApplyBitmapEffect', 'use the Effects menu'); }
  // Trace(TraceType, Smoothing, DetailLevel, ColorMode, ColorCount): the
  // settings of a trace, which Finish runs (#4537).
  Trace(TraceType, Smoothing, DetailLevel, ColorMode, ColorCount) {
    return new TraceSettings(this.id, TraceType, Smoothing, DetailLevel, ColorMode, ColorCount);
  }
}
const __tracePreset = { 0: 'line_art', 1: 'logo', 2: 'detailed_logo', 3: 'clipart', 4: 'low_quality',
  5: 'high_quality', 6: 'technical', 7: 'line_drawing' };
// The settings of Bitmap.Trace: what a macro sets is passed to the trace
// when it calls Finish; what it leaves alone keeps the preset's value.
class TraceSettings {
  constructor(id, TraceType, Smoothing, DetailLevel, ColorMode, ColorCount) {
    this.id = id;
    this.TraceType = TraceType === undefined ? cdrTraceLogo : TraceType;
    this.Smoothing = Smoothing;
    this.DetailLevelPercent = DetailLevel;
    this.CornerSmoothness = undefined;
    this.ColorMode = ColorMode;
    this.ColorCount = ColorCount;
    this.RemoveBackground = undefined;
    this.MergeAdjacentObjects = undefined;
    this.RemoveOverlap = undefined;
    this.GroupObjectsByColor = undefined;
    this.DeleteOriginalObject = false;
  }
  get DetailLevel() { return this.DetailLevelPercent; }
  set DetailLevel(v) { this.DetailLevelPercent = v; }
  Finish() {
    const a = { id: this.id, preset: __tracePreset[this.TraceType] || 'logo',
      delete_original: !!this.DeleteOriginalObject };
    const n = (k, v) => { if (v !== undefined && v !== null && v !== '') a[k] = Number(v); };
    const b = (k, v) => { if (v !== undefined && v !== null) a[k] = !!v; };
    n('smoothing', this.Smoothing);
    n('detail', this.DetailLevelPercent);
    n('corner_smoothness', this.CornerSmoothness);
    if (this.ColorCount) a.colors = Math.round(Number(this.ColorCount));
    if (this.ColorMode !== undefined && this.ColorMode !== null) {
      const m = __imageMode[this.ColorMode];
      if (m === 'bw' || m === 'gray' || m === 'rgb') a.mode = m;
    }
    b('remove_background', this.RemoveBackground);
    b('merge_adjacent', this.MergeAdjacentObjects);
    b('remove_overlap', this.RemoveOverlap);
    b('group_by_color', this.GroupObjectsByColor);
    const r = __call('vg_bitmap_trace', a);
    return new ShapeRange(r.id ? [r.id] : []);
  }
}
__def(Shape, 'Bitmap', function () { return this._info().kind === 'bitmap' ? new __Bitmap(this.id) : null; });

// Curves: the nodes chosen with the Shape tool, areas.
class __NodeRange {
  constructor(id, indices) { this.id = id; this.indices = indices; }
  get Count() { return this.indices.length; }
  Item(Index) { const i = this.indices[Index - 1]; return i === undefined ? null : new __Node(this.id, i); }
  get FirstNode() { if (!this.indices.length) throw new Error('No node is selected'); return this.Item(1); }
  get LastNode() { if (!this.indices.length) throw new Error('No node is selected'); return this.Item(this.Count); }
  [Symbol.iterator]() { return __iter(this.indices.map(i => new __Node(this.id, i))); }
}
__ShapeCurve.prototype.Selection = function () { return new __NodeRange(this.id, __call('vg_node_selection', { id: this.id }).indices); };
__def(__ShapeCurve, 'Area', function () { return __call('vg_area', { id: this.id }).total / (__f() * __f()); });
__def(__SubPath, 'Area', function () { return __call('vg_area', { id: this.id }).subpaths[this.i] / (__f() * __f()); });
__def(__Nodes, 'FirstNode', function () { return this.First; });
__def(__Nodes, 'LastNode', function () { return this.Last; });

// Text: overflow, words, character ranges, line spacing.
__def(__Text, 'Overflow', function () { return __call('vg_overflow', { id: this.id }).overflow; });
class __TextRange {
  constructor(id, start, end) { this.id = id; this.start = start; this.end = end; }
  // Rebuild the spans so [start, end) is its own span(s), then let `f`
  // change those.
  _edit(f) {
    const k = __call('vg_kind', { id: this.id });
    const out = [];
    let pos = 0;
    for (const sp of k.spans) {
      const chars = Array.from(sp.text);
      const a = Math.max(0, Math.min(chars.length, this.start - pos));
      const b = Math.max(0, Math.min(chars.length, this.end - pos));
      const parts = [[0, a, false], [a, b, true], [b, chars.length, false]];
      for (const [x, y, inside] of parts) {
        if (y <= x) continue;
        const piece = Object.assign({}, sp, { text: chars.slice(x, y).join('') });
        if (inside) f(piece);
        out.push(piece);
      }
      pos += chars.length;
    }
    k.spans = out;
    __call('vg_set_kind', { id: this.id, kind: k });
  }
  _first() {
    const k = __call('vg_kind', { id: this.id });
    let pos = 0;
    for (const sp of k.spans) { const n = Array.from(sp.text).length; if (this.start < pos + n) return sp; pos += n; }
    return k.spans[k.spans.length - 1];
  }
  get Text() { return Array.from(new __Story(this.id).Text).slice(this.start, this.end).join(''); }
  get Start() { return this.start; }
  get End() { return this.end; }
  get Size() { return this._first().size_pt; }
  set Size(v) { this._edit(s => { s.size_pt = Number(v); }); }
  get Font() { return this._first().font_family; }
  set Font(v) { this._edit(s => { s.font_family = String(v); }); }
  get Bold() { return !!this._first().bold; }
  set Bold(v) { this._edit(s => { s.bold = !!v; }); }
  get Italic() { return !!this._first().italic; }
  set Italic(v) { this._edit(s => { s.italic = !!v; }); }
  get Fill() {
    const me = this;
    return { get UniformColor() { const f = me._first().fill; return new Color(f && f.fill === 'solid' ? __plain(f) : { model: 'rgb', r: 0, g: 0, b: 0 },
      (nv) => me._edit(s => { s.fill = Object.assign({ fill: 'solid' }, nv); })); } };
  }
}
__Story.prototype.Range = function (Start, End) { return new __TextRange(this.id, Start, End); };
__def(__Story, 'Words', function () {
  const t = Array.from(this.Text), list = [];
  let i = 0;
  while (i < t.length) {
    while (i < t.length && /\s/.test(t[i])) i++;
    const s = i;
    while (i < t.length && !/\s/.test(t[i])) i++;
    if (i > s) list.push(new __TextRange(this.id, s, i));
  }
  return { Count: list.length, Item: (n) => list[n - 1], [Symbol.iterator]: () => __iter(list) };
});
__def(__Story, 'Characters', function () {
  const n = Array.from(this.Text).length, id = this.id;
  const list = () => Array.from({ length: n }, (_, i) => new __TextRange(id, i, i + 1));
  return { Count: n, Item: (i) => new __TextRange(id, i - 1, i), [Symbol.iterator]: () => __iter(list()) };
});
__def(__Story, 'LineSpacing', function () { return this.k.para.leading_pct; },
  function (v) { const k = this.k; k.para.leading_pct = Number(v); this.put(k); });
__def(__Story, 'LanguageID', function () { return __no('Story.LanguageID', 'text has no language of its own'); });
Document.prototype.Close = function () { return __no('Document.Close', 'a macro works on the drawing that stays open'); };

// Moving between layers, stacking order, clip frames, picking.
Shape.prototype.MoveToLayer = function (Layer) { __call('vg_move_to_layer', { id: this.id, layer: Layer.id }); };
ShapeRange.prototype.MoveToLayer = function (Layer) { for (const id of this._ids()) __call('vg_move_to_layer', { id: id, layer: Layer.id }); };
Shape.prototype.OrderIsInFrontOf = function (Shape) {
  const a = __call('vg_zorder', { id: this.id }).rank, b = __call('vg_zorder', { id: __ids(Shape)[0] }).rank;
  return a > b;
};
// Into a clip frame: `Shape` becomes the frame (or takes more contents);
// CenterInContainer true centres the contents on it first, otherwise they
// stay where they are.
function __toClipFrame(ids, Shape, CenterInContainer) {
  const frame = __ids(Shape)[0];
  if (frame === undefined) throw new Error('AddToClipFrame needs a shape to be the frame');
  if (ids.length && (CenterInContainer === true || CenterInContainer === cdrTrue)) {
    const b = __call('vg_bounds', { ids: ids }), f = __call('vg_bounds', { ids: [frame] });
    const dx = (f.x0 + f.x1) / 2 - (b.x0 + b.x1) / 2, dy = (f.y0 + f.y1) / 2 - (b.y0 + b.y1) / 2;
    if (dx || dy) __xf(ids, __M.move(dx, dy));
  }
  __call('vg_place_inside', { ids: ids, frame: frame });
}
Shape.prototype.AddToClipFrame = function (Shape, CenterInContainer) { __toClipFrame([this.id], Shape, CenterInContainer); };
ShapeRange.prototype.AddToClipFrame = function (Shape, CenterInContainer) { __toClipFrame(this._ids(), Shape, CenterInContainer); };

// Other names macros call members by (#2968: a macro that puts each
// object into its own clip frame stopped with error 438). The names are
// other programs' own, which this repository does not write (AGENTS.md
// rule 3), so they are known by the FNV-1a hash of their lowercase
// spelling: a member the object lacks, whose name hashes to an entry
// here, is the member the entry names.
function __nameHash(name) {
  let h = 0x811c9dc5;
  const s = String(name).toLowerCase();
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i) & 0xff;
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h;
}
const __memberAliases = new Map([
  [2263586344, 'AddToClipFrame'],
  [2726451344, 'ClipFrame'],
  [3631069424, 'ClipFrameParent'],
]);
globalThis.__member_alias = function (name) { return __memberAliases.get(__nameHash(name)); };
for (const cls of [Shapes, ShapeRange]) {
  cls.prototype.FindAnyOfType = function (...Types) {
    const list = cls === Shapes ? this._list : this._ids();
    return new ShapeRange(list.filter(id => Types.includes(__typeOf(__call('vg_info', { id: id })))));
  };
}
Page.prototype.SelectShapesAtPoint = function (x, y, SelectUnfilled) {
  const px = __mm(x), py = __mm(y);
  const hit = __call('page_shapes', { page: this.id }).ids.filter(id => {
    const b = __call('vg_bounds', { ids: [id] });
    return px >= b.x0 && px <= b.x1 && py >= b.y0 && py <= b.y1;
  });
  __call('select', { ids: hit, add: false });
  return new ShapeRange(hit);
};
Layer.prototype.ImportEx = function (FileName) {
  const layer = this;
  // A file that is not there fails here, before Finish (#4512): macros
  // try each extension in turn and finish the one that worked.
  if (!__call('vg_file_exists', { path: String(FileName) }).yes) throw new Error('File not found: ' + FileName);
  return { Finish() { return layer.Import(FileName); }, Reset() { } };
};
// Drawing, importing or pasting on a layer of another page makes that
// page the active one, as macros that build each page through
// `Pages(i).ActiveLayer` and then work on `ActivePage` expect (#4512).
for (const m of ['CreateRectangle', 'CreateRectangle2', 'CreateRectangleRect', 'CreateEllipse', 'CreateEllipse2',
  'CreatePolygon', 'CreatePolygon2', 'CreateCurve', 'CreateLineSegment', 'CreateCurveSegment', 'CreateArtisticText',
  'CreateParagraphText', 'Import', 'ImportEx', 'ImportBitmap', 'CreateBitmap', 'Paste', 'PasteEx']) {
  const f = Layer.prototype[m];
  if (typeof f !== 'function') continue;
  // The parameter names (`__params`, for named arguments) are set on the
  // wrapper after the model loads, as on every method.
  const wrapped = function (...args) { __call('vg_use_layer_page', { layer: this.id }); return f.apply(this, args); };
  Layer.prototype[m] = wrapped;
}
__def(Document, 'DrawingOriginX', function () { return 0; }, function (v) { if (v) __no('Document.DrawingOriginX', 'the origin is the page corner'); });
__def(Document, 'DrawingOriginY', function () { return 0; }, function (v) { if (v) __no('Document.DrawingOriginY', 'the origin is the page corner'); });
__def(Document, 'DesktopLayer', function () { return __no('Document.DesktopLayer', 'there is no desktop layer'); });
__View.prototype.ToFitShapeRange = function () { };
__View.prototype.GetViewArea = function () { return __no('ActiveView.GetViewArea'); };
Application.Quit = function () { return __no('Application.Quit'); };
Color.prototype.UserAssignEx = function () { return __no('Color.UserAssignEx', 'macros cannot open the colour picker'); };
Color.prototype.UserAssign = Color.prototype.UserAssignEx;
Layer.prototype.PasteSpecial = function () { return __no('Layer.PasteSpecial', 'the clipboard is not open to macros'); };
__def(Fill, 'Pattern', function () { return { get Type() { return __no('Fill.Pattern'); } }; });
__def(Shape, 'StartShape', function () { return __no('Shape.StartShape', 'connectors are not objects of their own'); });
__Bitmap.prototype.GetPixelColor = function () { return __no('Bitmap.GetPixelColor'); };

// ----- Palettes -----------------------------------------------------------
// Application.Palettes: the Palette Manager's palettes, each a 1-based list
// of named colours; Document.Palette: the drawing's own palette. A spot
// colour's Name is its ink's name, so macros find inks by name.

class Palette {
  constructor(p) { this._p = p; }
  get Name() { return this._p.name; }
  get ColorCount() { return this._p.colors.length; }
  Color(Index) {
    const e = this._p.colors[Index - 1];
    if (!e) throw new Error('The index is out of range: ' + Index);
    const c = new Color(JSON.parse(JSON.stringify(e.color)));
    c._name = e.name;
    return c;
  }
  get Colors() {
    const n = this._p.colors.length;
    return { Count: n, Item: (i) => this.Color(i),
      [Symbol.iterator]: () => __iter(Array.from({ length: n }, (_, i) => this.Color(i + 1))) };
  }
  FindColor(Name) {
    const i = this._p.colors.findIndex(e => e.name.toLowerCase() === String(Name).toLowerCase());
    return i < 0 ? null : this.Color(i + 1);
  }
  // The document palette can be changed (#5835); the Palette Manager's
  // palettes are read only.
  RemoveColor(Index) {
    if (!this._doc) return __no('Palette.RemoveColor', 'only the document palette can be changed by macros');
    __call('vg_doc_palette_remove', { index: Number(Index) });
    this._p.colors.splice(Number(Index) - 1, 1);
  }
  AddColor(Color, Index) {
    if (!this._doc) return __no('Palette.AddColor', 'only the document palette can be changed by macros');
    __call('vg_doc_palette_add', { color: Color.v, index: Index === undefined ? 0 : Number(Index) });
    this._p = __call('vg_doc_palette', {});
  }
}
class __Palettes {
  constructor() { this._list = __call('vg_palettes', {}).palettes; }
  get Count() { return this._list.length; }
  Item(IndexOrName) {
    const p = typeof IndexOrName === 'number' ? this._list[IndexOrName - 1]
      : this._list.find(q => q.name.toLowerCase() === String(IndexOrName).toLowerCase());
    if (!p) throw new Error('No palette ' + IndexOrName);
    return new Palette(p);
  }
  [Symbol.iterator]() { return __iter(this._list.map(p => new Palette(p))); }
}
Object.defineProperty(Application, 'Palettes', { get() { return new __Palettes(); }, configurable: true });
Object.defineProperty(globalThis, 'Palettes', { get() { return new __Palettes(); }, configurable: true });
__def(Document, 'Palette', function () { const p = new Palette(__call('vg_doc_palette', {})); p._doc = true; return p; });
// Document.AddColorsToDocPalette (#5835): the colours the drawing uses join
// the document palette; with AddBitmapColors, also the colours its pictures
// use most, up to MaxBitmapColors a picture (16 when left out).
Document.prototype.AddColorsToDocPalette = function (AddBitmapColors, MaxBitmapColors) {
  __call('vg_add_doc_colors', { bitmaps: !!AddBitmapColors, max: MaxBitmapColors === undefined ? 0 : Number(MaxBitmapColors) });
};
__def(Color, 'Name', function () {
  if (this._name) return this._name;
  if (this.v.model === 'spot') return __call('vg_ink_name', { ink: this.v.ink }).name;
  return '';
});

// ----- Contours, outlines as objects, copies on another layer --------------
// cdrContourDirection, as the published reference numbers it.
const cdrContourToCenter = 0, cdrContourInside = 1, cdrContourOutside = 2;
globalThis.cdrContourToCenter = cdrContourToCenter;
globalThis.cdrContourInside = cdrContourInside;
globalThis.cdrContourOutside = cdrContourOutside;
// Shape.CreateContour(Direction, Offset, Steps, BlendType, OutlineColor,
// FillColor, ...): a contour effect on the object; the effect it gives
// back separates into plain objects.
Shape.prototype.CreateContour = function (Direction, Offset, Steps, BlendType, OutlineColor, FillColor) {
  const args = { id: this.id, direction: Direction === undefined ? cdrContourOutside : Direction,
    offset: __mm(Offset === undefined ? 1 : Offset), steps: Steps === undefined ? 1 : Steps };
  if (FillColor && FillColor.v) args.fill = FillColor.v;
  const r = __call('vg_add_contour', args);
  return new __Effect(this.id, { kind: 'contour', index: r.index });
};
Outline.prototype.ConvertToObject = function () {
  const ids = this.o._ids();
  let last = null;
  for (const id of ids) last = new Shape(__call('vg_outline_to_object', { id: id }).id);
  return last;
};
for (const cls of [Shape, ShapeRange, SelectionShape]) {
  cls.prototype.CopyToLayer = function (Layer) {
    return new ShapeRange(__call('vg_copy_to_layer', { ids: this._ids(), layer: Layer.id }).ids);
  };
}

// ----- PDF settings ---------------------------------------------------------
// Document.PDFSettings: the range PublishToPDF writes (the whole drawing or
// the current page). TraceDraw's PDF always keeps spot inks and overprint,
// so a named settings style loads and saves without changing anything.
const pdfWholeDocument = 0, pdfCurrentPage = 1, pdfDocuments = 2, pdfPageRange = 3, pdfSelection = 4;
Object.assign(globalThis, { pdfWholeDocument, pdfCurrentPage, pdfDocuments, pdfPageRange, pdfSelection });
class __PdfSettings {
  get _s() { if (!__vg.pdf) __vg.pdf = { range: pdfWholeDocument }; return __vg.pdf; }
  get PublishRange() { return this._s.range; }
  set PublishRange(v) {
    if (v !== pdfWholeDocument && v !== pdfCurrentPage) __no('PDFSettings.PublishRange', 'the whole drawing or the current page');
    this._s.range = v;
  }
  Load(Name) { return true; }
  Save(Name) { }
  ShowDialog() { return true; }
  Reset() { this._s.range = pdfWholeDocument; }
}
__def(Document, 'PDFSettings', function () { return new __PdfSettings(); });

// ----- More members published macros call (#4315) --------------------------

// Aligning a range as one: the same as aligning it, which already moves
// the range as a whole.
for (const cls of [Shape, ShapeRange, SelectionShape]) {
  cls.prototype.AlignRangeToPageCenter = function (Type) { this.AlignToPageCenter(Type); };
  cls.prototype.AlignRangeToPage = function (Type) { this.AlignToPage(Type); };
  cls.prototype.AlignRangeToShape = function (Type, Shape) { this.AlignToShape(Type, Shape); };
  cls.prototype.AlignRangeToPoint = function (Type, x, y) { this.AlignToPoint(Type, x, y); };
  // SetPositionEx(ReferencePoint, x, y): that point of the box goes to (x, y).
  cls.prototype.SetPositionEx = function (ReferencePoint, x, y) {
    const p = __refPoint(this._b(), ReferencePoint);
    __xf(this._ids(), __M.move(__mm(x) - p[0], __mm(y) - p[1]));
  };
  // BoundingBox: the box as a rectangle, in the document's unit.
  __def(cls, 'BoundingBox', function () {
    const b = this._b();
    return new Rect(__un(b.x0), __un(b.y0), __un(b.x1 - b.x0), __un(b.y1 - b.y0));
  });
}
// A rectangle (x, y the lower left corner), as BoundingBox gives it and
// CreateRectangleRect takes it.
class Rect {
  constructor(x, y, Width, Height) { this.x = x || 0; this.y = y || 0; this.Width = Width || 0; this.Height = Height || 0; }
  get Left() { return this.x; }
  get Bottom() { return this.y; }
  get Right() { return this.x + this.Width; }
  get Top() { return this.y + this.Height; }
  get CenterX() { return this.x + this.Width / 2; }
  get CenterY() { return this.y + this.Height / 2; }
  SetPosition(x, y) { this.x = x; this.y = y; }
  Resize(Width, Height) { this.Width = Width; this.Height = Height; }
  Inflate(Left, Top, Right, Bottom) {
    this.x -= Left || 0; this.y -= Bottom || 0;
    this.Width += (Left || 0) + (Right || 0); this.Height += (Top || 0) + (Bottom || 0);
  }
  CopyAssign(r) { this.x = r.x; this.y = r.y; this.Width = r.Width; this.Height = r.Height; }
  GetCopy() { return new Rect(this.x, this.y, this.Width, this.Height); }
}
globalThis.Rect = Rect;
Application.CreateRect = function (x, y, Width, Height) { return new Rect(x, y, Width, Height); };
globalThis.CreateRect = Application.CreateRect;
Layer.prototype.CreateRectangleRect = function (Rect, RadiusUL, RadiusUR, RadiusLR, RadiusLL) {
  return this.CreateRectangle2(Rect.x, Rect.y, Rect.Width, Rect.Height, RadiusUL || 0, RadiusUR || 0, RadiusLR || 0, RadiusLL || 0);
};
// OrderReverse: the range's objects swap their stacking order.
ShapeRange.prototype.OrderReverse = function () {
  const ids = this._ids();
  for (let i = ids.length - 1; i >= 0; i--) __call('vg_order', { ids: [ids[i]], op: 'front' });
};
SelectionShape.prototype.OrderReverse = function () { new ShapeRange(this._ids()).OrderReverse(); };

// Page: text found and replaced across the page, objects in a rectangle.
function __pageTexts(page) {
  return __find(__call('page_shapes', { page: page.id }).ids, undefined, undefined, true, undefined)
    .filter(id => __call('vg_info', { id: id }).kind === 'text');
}
// TextFind(Text, CaseSensitive): the first text object holding the words
// is selected (ActiveShape); false when none does.
Page.prototype.TextFind = function (Text, CaseSensitive) {
  const want = CaseSensitive ? String(Text) : String(Text).toLowerCase();
  for (const id of __pageTexts(this)) {
    const t = new __Story(id).Text;
    if ((CaseSensitive ? t : t.toLowerCase()).indexOf(want) >= 0) {
      __call('select', { ids: [id], add: false });
      return true;
    }
  }
  return false;
};
// TextReplace(OldText, NewText, CaseSensitive, WholeWord): in every text
// object of the page; true when something changed.
Page.prototype.TextReplace = function (OldText, NewText, CaseSensitive, WholeWord) {
  const esc = String(OldText).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(WholeWord ? '\\b' + esc + '\\b' : esc, CaseSensitive ? 'g' : 'gi');
  let any = false;
  for (const id of __pageTexts(this)) {
    const st = new __Story(id), t = st.Text;
    const out = t.replace(re, String(NewText));
    if (out !== t) { st.Text = out; any = true; }
  }
  return any;
};
// SelectShapesFromRectangle(x1, y1, x2, y2, Touch): the objects of the
// page inside the rectangle (or touching it) are selected and returned.
function __shapesInRect(ids, x1, y1, x2, y2, Touch) {
  const r = { x0: Math.min(__mm(x1), __mm(x2)), x1: Math.max(__mm(x1), __mm(x2)), y0: Math.min(__mm(y1), __mm(y2)), y1: Math.max(__mm(y1), __mm(y2)) };
  return ids.filter(id => {
    const b = __call('vg_bounds', { ids: [id] });
    if (Touch) return b.x0 <= r.x1 && b.x1 >= r.x0 && b.y0 <= r.y1 && b.y1 >= r.y0;
    return b.x0 >= r.x0 && b.x1 <= r.x1 && b.y0 >= r.y0 && b.y1 <= r.y1;
  });
}
Page.prototype.SelectShapesFromRectangle = function (x1, y1, x2, y2, Touch) {
  const ids = __shapesInRect(this.SelectableShapes._list, x1, y1, x2, y2, Touch);
  __call('select', { ids: ids, add: false });
  return new ShapeRange(ids);
};
Layer.prototype.SelectShapesFromRectangle = function (x1, y1, x2, y2, Touch) {
  const ids = __shapesInRect(__call('shapes', { layer: this.id }).ids, x1, y1, x2, y2, Touch);
  __call('select', { ids: ids, add: false });
  return new ShapeRange(ids);
};

// The guidelines as a layer (GuidesLayer): new guidelines, and the
// guidelines as shapes, so that `SelectableShapes.All.Delete` removes them.
// The master page's are on every page.
class __GuidesRange {
  constructor(page, list) { this.page = page; this.list = list; }
  get Count() { return this.list.length; }
  Item(i) { return new __GuideShape(this.page, this.list[i - 1]); }
  All() { return this; }
  Delete() { for (const i of this.list.slice().sort((a, b) => b - a)) __call('vg_delete_guide', { page: this.page, index: i }); this.list = []; }
  [Symbol.iterator]() { return __iter(this.list.map(i => new __GuideShape(this.page, i))); }
}
class __GuidesLayer {
  constructor(page) { this._l = { page: page }; }
  get Name() { return 'Guides'; }
  get IsGuidesLayer() { return true; }
  get Visible() { return true; }
  set Visible(v) { }
  get Editable() { return true; }
  set Editable(v) { }
  get Printable() { return false; }
  get Master() { return this._l.page === 0; }
  get _all() { return __call('vg_guides', { page: this._l.page }).guides.map((_, i) => i); }
  get Shapes() { return new __GuidesRange(this._l.page, this._all); }
  get SelectableShapes() { return new __GuidesRange(this._l.page, this._all); }
}
__GuidesLayer.prototype.CreateGuide = Layer.prototype.CreateGuide;
__GuidesLayer.prototype.CreateGuideAngle = Layer.prototype.CreateGuideAngle;
__def(Page, 'GuidesLayer', function () { return new __GuidesLayer(this.id); });
__def(Document, 'GuidesLayer', function () { return new __GuidesLayer(0); });
__GuideShape.prototype.Delete = function () { __call('vg_delete_guide', { page: this.page, index: this.index }); };

// The version of the format the drawing was opened from: the object
// model's own.
__def(Document, 'SourceFileVersion', function () { return Application.VersionMajor; });
Document.prototype.ClearUndoList = function () { };

// Export options (StructExportOptions): the resolution, the size in
// pixels and the rest, which Export reads.
class StructExportOptions {
  constructor() {
    this.ResolutionX = 0; this.ResolutionY = 0; this.SizeX = 0; this.SizeY = 0;
    this.AntiAliasingType = 1; this.ImageType = 4; this.Overwrite = true;
    this.Transparent = false; this.Dithered = false; this.UseColorProfile = true;
    this.MaintainAspect = true; this.Compression = 0; this.MaintainLayers = false;
  }
}
globalThis.StructExportOptions = StructExportOptions;
// Save and import options (#4512): what macros set before SaveAs and
// ImportEx; SaveAs and Import take the file, these only carry the
// settings.
class StructSaveAsOptions {
  constructor() {
    this.EmbedICCProfile = false; this.EmbedVBAProject = false; this.Filter = 0; this.IncludeCMXData = false;
    this.Overwrite = true; this.Range = 0; this.ThumbnailSize = 0; this.Version = 0; this.KeepAppearance = true;
  }
}
globalThis.StructSaveAsOptions = StructSaveAsOptions;
class StructImportOptions {
  constructor() {
    this.MaintainLayers = false; this.LinkBitmapExternally = false; this.Mode = 0; this.ImageType = 0;
    this.ResampleWidth = 0; this.ResampleHeight = 0; this.CropLeft = 0; this.CropTop = 0; this.CropWidth = 0;
    this.CropHeight = 0; this.UseOPILinks = false; this.ExtractICCProfile = false; this.CombineMultilayerBitmaps = false;
  }
}
globalThis.StructImportOptions = StructImportOptions;
Application.CreateStructSaveAsOptions = function () { return new StructSaveAsOptions(); };
Application.CreateStructImportOptions = function () { return new StructImportOptions(); };
Application.CreateStructExportOptions = function () { return new StructExportOptions(); };
globalThis.CreateStructExportOptions = Application.CreateStructExportOptions;
{
  const plain = Document.prototype.Export;
  Document.prototype.Export = function (FileName, Filter, Range, Options, PaletteOptions) {
    if (!Options || typeof Options !== 'object') return plain.call(this, FileName, Filter, Range, Options, PaletteOptions);
    __call('vg_export', { path: String(FileName), format: __filterExt[Filter] || '', page: this._d.page,
      selection: Range === cdrSelection,
      w: Number(Options.SizeX) || 0, h: Number(Options.SizeY) || 0, dpi: Number(Options.ResolutionX) || 0 });
  };
  const ex = Document.prototype.ExportEx;
  Document.prototype.ExportEx = function (FileName, Filter, Range, Options, PaletteOptions) {
    if (!Options || typeof Options !== 'object') return ex.call(this, FileName, Filter, Range, Options, PaletteOptions);
    return new ExportFilter({ path: String(FileName), format: __filterExt[Filter] || '', page: this._d.page,
      selection: Range === cdrSelection,
      w: Number(Options.SizeX) || 0, h: Number(Options.SizeY) || 0, dpi: Number(Options.ResolutionX) || 0 });
  };
}

// The script tools of the drawing suites macros are written for, by
// their other name: a file box that asks which file to open or where to
// save (GetFileBox), and the folder box (GetFolder); "" when the user
// cancels. `__filebox(filter, title, mode, file, folder)`, mode 0 open, 1
// save, 2 a folder, is the app's.
const __scriptTools = {
  GetFileBox(Filter, Title, Type, File, Extension, Folder, Button) {
    return __filebox(String(Filter === undefined ? '' : Filter), String(Title === undefined ? '' : Title),
      Number(Type) === 1 ? 1 : 0, String(File === undefined ? '' : File), String(Folder === undefined ? '' : Folder));
  },
  GetFolder(InitialFolder, Title) {
    return __filebox('', String(Title === undefined ? '' : Title), 2, '', String(InitialFolder === undefined ? '' : InitialFolder));
  },
};
__scriptTools.GetFileBox.__params = ['filter', 'title', 'type', 'file', 'extension', 'folder', 'button'];
__scriptTools.GetFolder.__params = ['initialfolder', 'title'];
globalThis.ScriptTools = __scriptTools;
__memberAliases.set(458405708, 'ScriptTools');
