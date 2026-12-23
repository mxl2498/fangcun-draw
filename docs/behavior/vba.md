# VBA macros

## Object model

VBA macros are compiled to JavaScript and run against the object model
VBA macros for drawing suites use (`scripting::run_vgcore`,
`apps/tracedraw/src/scripting/vg_model.js` over the `vg_*` host methods
in `scripting/vg.rs`). Member names, argument names and order, 1-based
indexes and the `cdr*` constants are the ones those macros are written
against, so the compiled code calls them unchanged. TraceDraw's own
JavaScript object model (the Scripts panel, lengths in millimetres) is
separate and unchanged.

Rules that hold everywhere:

- **Units.** Every length (positions, sizes, outline widths, radii,
  page sizes) is in `ActiveDocument.Unit`: inches unless the macro sets
  it (`cdrInch`, `cdrMillimeter`, `cdrCentimeter`, `cdrPoint`, `cdrPica`,
  `cdrPixel` = 1/96 in, `cdrFoot`, `cdrYard`, `cdrMeter`, `cdrKilometer`,
  `cdrMile`, `cdrDidots`, `cdrCicero`, `cdrAgate`, `cdrTenthMicron`).
  The unit holds for the rest of the run. Coordinates start at the
  page's lower left corner, y up; angles are degrees, counter-clockwise.
- **Reference point.** `ActiveDocument.ReferencePoint` (`cdrCenter`
  unless set; `cdrTopLeft`, `cdrBottomLeft`...) is the point
  `PositionX`/`PositionY` read, `SetPosition` places and `SetSize` and
  `Stretch` scale about.
- **One step.** Everything a run changes is one undo step;
  `BeginCommandGroup`/`EndCommandGroup` are accepted and change nothing.
  A failure keeps the changes made before it.
- **Out parameters.** Methods that hand values back through ByRef
  arguments return them as an array in parameter order: `GetPosition`
  gives `[x, y]`, `GetSize` `[w, h]`, `GetBoundingBox` `[x, y, w, h]`.
- **Named arguments.** Methods are declared with their published
  parameter names (`Left`, `Top`, `Right`, `Bottom`, `CornerUL`...), so
  named arguments match by name.
- **Collections** are 1-based, take an index or a name in `Item`, have
  `Count`, and iterate (`For Each`) in drawing order.

### Application (also global)

`ActiveDocument`, `ActivePage`, `ActiveLayer`, `ActiveSelection` (the
selection as one object, type `cdrSelectionShape`, with `Shapes`),
`ActiveSelectionRange`, `ActiveShape` (the first selected object),
`ActiveVirtualLayer` (the active layer), `FontList` (the installed
font families by name, from 1: `Count`, `Item`, For Each),
`ActiveWindow` (`Refresh` accepted without effect; `ActiveView`, below),
`Documents` (the active drawing only), `Version` "27.0", `VersionMajor`
27, `VersionMinor`, `Name` "TraceDraw", `Visible`, `Optimization`,
`EventsEnabled`, `Refresh`, `CreateColor(ColorString)` ("#RRGGBB",
"RGB255,USER,r,g,b", "CMYK100,USER,c,m,y,k", "GRAY255,USER,v"),
`CreateRGBColor`, `CreateCMYKColor`, `CreateGrayColor`,
`CreateHSBColor`, `CreateShapeRange`, `CreateCurve`, `OutlineStyles`
(`OutlineStyles(0)` the solid line, 1 to 3 the dashes the Outline Pen
dialog offers, `Count`, `Item`), `ArrowHeads` (`ArrowHeads(0)`, no
arrowhead; other numbers give none either). `CreateDocument`
and `OpenDocument` raise an error: a macro works on the active drawing.
`Status` (`BeginProgress`, `Progress`, `EndProgress`, `SetMainText`:
the text and percentage go to the status line), `ColorManager`
(`DefaultColorContext` profile names, `ColorEngine`), `CorelScript`
(`RedrawScreen`, no effect), `UILanguage`, `CreateStructCreateOptions`.

`VBE` (#5175) is the running macro's own project, enough for a macro
that installs its form from code: `VBProjects` (that project only) and
`ActiveVBProject`, with `Name` and `VBComponents` (`Count`, `Item` by
number or name, For Each, `Add(1)` a module, `Add(2)` a class, `Add(3)`
a form, `Remove`). A component has `Name` (settable), `Type`,
`Properties("Caption")`, `("Width")`, `("Height")`, `CodeModule`
(`CountOfLines`, `CountOfDeclarationLines`, `Lines`, `AddFromString`,
`InsertLines`, `DeleteLines`, `ReplaceLine`) and, for a form,
`Designer`: `Caption`, `Width`, `Height` and `Controls` (`Add(ProgID,
Name)` with `Forms.Label.1`, `Forms.TextBox.1`, `Forms.CommandButton.1`,
`Forms.CheckBox.1`, `Forms.OptionButton.1`, `Forms.ToggleButton.1`,
`Forms.ComboBox.1`, `Forms.ListBox.1`; `Remove`, `Count`, `Item`), each
control with `Name`, `Left`, `Top`, `Width`, `Height`, `Caption`,
`Text`/`Value`, `ControlTipText`, `Tag`, `Enabled`, `Visible`,
`Default`, `Cancel`, `MultiLine`, `WordWrap`, `GroupName`, `Font` and
`AddItem`. What the macro changes is kept in the project and its copy
when the run ends (or waits for the user): the new form compiles with
the project and shows with `Show` from the next run on, in later
sessions too. A script of the Scripts panel has no project, and
`VBE` raises an error there.

### Document

`Unit`, `ReferencePoint`, `Pages`, `PageCount`, `ActivePage`,
`ActiveLayer`, `ActiveShape`, `Selection()`, `SelectionRange()`,
`SelectableShapes`, `ClearSelection`, `SelectAll`, `BeginCommandGroup`,
`EndCommandGroup`, `AddPages(n)`, `AddPagesEx(n, Width, Height)`,
`InsertPages(n, BeforePage, Page)`, `InsertPagesEx(n, BeforePage, Page,
Width, Height)`, `LogCreateShapeRange` and `LogCreateShape` (they return
what they are given: a macro's changes are one undo step already),
`CreateCurve`, `Save` (to its file),
`SaveAs(FileName)` (`.cdr`, else the native format), `Export(FileName,
Filter)`, `ExportEx` and `ExportBitmap(FileName, Filter, Range,
ImageType, Width, Height, ResolutionX)` (both return a filter whose
`Finish` writes the file), `PublishToPDF`, `Name`, `Title`, `FileName`,
`FilePath`, `FullFileName`, `Dirty`, `Resolution`. Export writes the
active page: SVG, PDF (all pages), EPS, CDR, the native format, PNG, JPEG,
BMP, TIFF, GIF and WebP, chosen by the `cdr*` filter constant or by the
file's extension; bitmaps at the resolution given, or scaled to
`Width` x `Height` pixels, else 96 dpi. `Undo` and `Redo` raise an error
(the run is one step).

### Page

`Shapes` (the objects on its layers), `Layers`, `AllLayers` (with the
master layers), `ActiveLayer`, `SelectableShapes` (on visible, unlocked
layers), `Name` (read and write), `Index`, `SizeWidth`, `SizeHeight`,
`SetSize`, `GetSize`, `Orientation` (`cdrPortrait`, `cdrLandscape`;
setting it swaps the sides), `Paper` (the paper size by name, such as
"A4", the user's saved sizes first, "" for a size of its own; set to a
name, the page takes that size in its orientation), `LeftX`, `RightX`, `TopY`, `BottomY`,
`CenterX`, `CenterY`, `Activate`, `Delete`, `CreateLayer`, `FindShapes`,
`FindShape`.

### Layer

`Shapes`, `Name`, `Visible`, `Printable`, `Editable`, `Master`,
`IsSpecialLayer`, `Page`, `Index`, `Activate`, `Delete`,
`MoveAbove(Layer)` and `MoveBelow(Layer)` (next to a layer of the same
page, #5176), and the
creation methods, which give new objects no fill and the default
outline:

- `CreateRectangle(Left, Top, Right, Bottom, CornerUL, CornerUR,
  CornerLR, CornerLL)`: corners as roundness, percent of half the
  shorter side.
- `CreateRectangle2(x, y, Width, Height, RadiusUL, RadiusUR, RadiusLR,
  RadiusLL)`: radii as lengths.
- `CreateEllipse(Left, Top, Right, Bottom, StartAngle, EndAngle, Pie)`,
  `CreateEllipse2(CenterX, CenterY, Radius1, Radius2, StartAngle,
  EndAngle, Pie)`.
- `CreatePolygon(Left, Top, Right, Bottom, Sides, SubPaths, Complexity,
  Star, StarComplexity, Sharpness)`, `CreatePolygon2(CenterX, CenterY,
  Radius, Sides)`.
- `CreateCurve(Curve)`: a curve built with `CreateCurve`,
  `CreateSubPath(x, y)`, `AppendLineSegment(x, y)`,
  `AppendCurveSegment2(x, y, StartingControlPointX,
  StartingControlPointY, EndingControlPointX, EndingControlPointY)` and
  `Closed`.
- `CreateLineSegment`, `CreateCurveSegment(StartX, StartY, EndX, EndY,
  StartingControlPointLength, StartingControlPointAngle,
  EndingControlPointLength, EndingControlPointAngle)`.
- `CreateArtisticText(Left, Bottom, Text, LanguageID, CharSet, Font,
  Size, Bold, Italic, Underline, Alignment)`,
  `CreateParagraphText(Left, Top, Right, Bottom, Text, ...)`.
- `Import(FileName)` (pictures).

### Shapes, ShapeRange and the selection

`Shapes` (of a layer, page or group): `Count`, `Item`, `All()`,
`Range(IndexArray)`, `AllExcluding`, `FindShapes(Name, Type, Recursive,
Query)`, `FindShape(Name, Type, StaticID, Recursive, Query)`.

`ShapeRange` (creatable with `New`): `Count`, `Item`, `Shapes`,
`FirstShape`, `LastShape`, `Add`, `AddRange`, `Remove`, `RemoveAll`,
`RemoveRange`, `IndexOf`, `Exists`, `Range`, `ReverseRange`, `Reverse`,
`Sort("@shape1.Left < @shape2.Left")` (Left, Right, Top, Bottom,
CenterX, CenterY, Width, Height, Name; `>` sorts down), `Group`,
`Combine`, `Ungroup`, `UngroupAll`, `BreakApart`, `Duplicate`, `Clone`,
`FindShapes`, `FindShape`, `AlignAndDistribute(MethodH, MethodV,
AlignTo, DistributeArea, ..., PointX, PointY, DistributeRect)` (align
to the range's last shape, the page edge or centre, or a point; spread
edges or centres, or make the gaps equal, across the range, the page or
a rectangle; the grid raises an error), `DistributeHorizontally`, `DistributeVertically`, and every geometry and
style member below, acting on the range as one.

Queries take comparisons of `@name`, `@type` (rectangle, ellipse,
curve, polygon, bitmap, text, group, symbol) and `@fill.type` (none,
uniform, fountain, pattern, texture) with `=` or `<>`, joined by `and`
and `or`: `"@type = 'rectangle' and @name <> 'Frame'"`.

### Shape

Shared with ranges and the selection:

- **Position and size:** `PositionX`, `PositionY`, `SizeWidth`,
  `SizeHeight`, `LeftX`, `RightX`, `TopY`, `BottomY`, `CenterX`,
  `CenterY` (read and write), `GetPosition`, `GetSize`,
  `GetBoundingBox`, `SetPosition`, `SetSize` (a zero or missing side
  keeps the proportions), `SetSizeEx(CenterX, CenterY, Width, Height)`,
  `SetBoundingBox(x, y, Width, Height, KeepAspect)`.
- **Transforms:** `Move`, `Rotate` (about the rotation centre),
  `RotateEx`, `Skew`, `SkewEx`, `Stretch`, `StretchEx`, `Flip(cdrFlip...)`.
- **Style:** `Fill`, `Outline`, `Transparency`, `ApplyUniformFill`,
  `ApplyNoFill`, `SetOutlineProperties`.
- **Edit:** `Delete`, `ConvertToCurves`.
- **Selection:** `AddToSelection`, `RemoveFromSelection`,
  `CreateSelection`.
- **Order:** `OrderToFront`, `OrderToBack`, `OrderForwardOne`,
  `OrderBackOne`, `OrderFrontOf`, `OrderBackOf`.
- **Alignment:** `AlignToShape(cdrAlign..., Shape)`, `AlignToPage`,
  `AlignToPageCenter`, `AlignToPoint`.
- **State:** `Locked`, `Visible`, `OverprintFill`, `OverprintOutline`.

`Shape` alone:

- **Identity:** `Type` (`cdrRectangleShape`, `cdrEllipseShape`,
  `cdrCurveShape`, `cdrPolygonShape`, `cdrBitmapShape`, `cdrTextShape`,
  `cdrGroupShape`, `cdrSymbolShape`; a clip frame reads as its frame's
  type), `Name`, `StaticID`, `IsValid`, `IsSame`, `Selected`.
- **Rotation:** `RotationAngle`, `RotationCenterX`, `RotationCenterY`
  (kept for the run).
- **Copies:** `Duplicate(OffsetX, OffsetY)` (with new ids inside groups
  too), `Clone`.
- **Shaping:** `BreakApart`, `BreakApartEx`, `Weld`, `Trim` and
  `Intersect(TargetShape, LeaveSource, LeaveTarget)` (they return the
  new curve).
- **Groups and frames:** `Ungroup`, `UngroupEx`, `UngroupAll`,
  `UngroupAllEx`, `Shapes` (a group's), `Layer`, `Page`, `ParentGroup`,
  `ClipFrame` (`Shapes` inside a clip frame), `ClipFrameParent`; macros
  that call these and `AddToClipFrame` by other programs' names reach
  them too (#2968, see below).
- **Views of the object:**
  - `Curve`: `Nodes`, `SubPaths`, `Segments`, `Closed`, `Length`.
    Nodes have `PositionX`, `PositionY`, `SetPosition`, `Move`, `Type`
    (`cdrCuspNode`, `cdrSmoothNode`, `cdrSymmetricalNode`), `IsEnding`,
    `SubPathIndex`, `Index` and `Delete`; subpaths have `Nodes`,
    `Closed`, `StartNode`, `EndNode`, `Segments` and `Length`; segments
    (of the curve or of one subpath, in the order of the nodes, a closed
    subpath ending with the segment back to its first node) have
    `StartNode`, `EndNode`, `SubPath`, `Index`, `Type`
    (`cdrLineSegment`, `cdrCurveSegment`), `Length` (along the curve),
    `StartingControlPointX/Y`, `EndingControlPointX/Y` (a straight
    segment's are its ends) and `GetPointPositionAt x, y, Offset,
    OffsetType`, which puts into x and y the point at `Offset` along the
    segment: `cdrRelativeSegmentOffset` (the default) a share of its
    length from 0 to 1, `cdrAbsoluteSegmentOffset` a length from its
    start, `cdrParamSegmentOffset` the curve's own parameter (#5176).
  - `Text`: `Type`, `Replace(OldText, NewText, CaseSensitive)` and
    `Story`, with `Text`, `Font`, `Size` in points, `Bold`, `Italic`,
    `Underline`, `BackgroundColor` (the colour behind the characters,
    `Nothing` for none) and `ApplyNoBackground` (#3518),
    `Alignment` (`cdrLeftAlignment`...), `Length`,
    `Characters.Count` and `Words.Count`.
  - `Rectangle`: `CornerUpperLeft`... as roundness, `RadiusUpperLeft`...
    as lengths, `SetRoundness`, `SetRadius`, `Width`, `Height`.
  - `Ellipse`: `StartAngle`, `EndAngle`, `Type`, `Pie`, `IsCircle`.
  - `Polygon`: `Sides`, `Type`, `Sharpness`.
  - `Bitmap`: `SizeWidth` and `SizeHeight` in pixels.
- **Data:** `Effects` (read only: `Count`, `Item(i).Type`), `ObjectData`
  and `Properties` (`Item(name).Value` read and write, `Get`, `Set`).

### Fill, Outline, Transparency

- **`Fill`:** `Type` (`cdrNoFill`, `cdrUniformFill`, `cdrFountainFill`,
  `cdrPatternFill`, `cdrTextureFill`; a mesh reads as uniform),
  `UniformColor` (a colour tied to the object: `RGBAssign` and the other
  assignments change the fill), `ApplyNoFill`, `ApplyUniformFill(Color)`,
  `ApplyFountainFill(StartColor, EndColor, Type, Angle)` (linear), and
  `CopyAssign`.
- **`Outline`:** `Type` (`cdrNoOutline`, `cdrOutline`), `Width`, `Color`
  (tied to the object like the fill's), `Style` (`DashCount`,
  `SetDashes`), `LineCaps`, `LineJoin`, `SetNoOutline`,
  `SetProperties(Width, Style, Color, StartArrow, EndArrow, BehindFill,
  ScaleWithShape, LineCaps, LineJoin, NibAngle, NibStretch, ...)` (the
  style from `OutlineStyles`; arrowheads, `DashDotLength`, `PenWidth`,
  `MiterLimit` and `Justification` are taken and left as they are), and
  `CopyAssign`.
- **`Transparency`:** `Uniform`, `ApplyUniformTransparency(Value)` (0 to
  100), `ApplyNoTransparency`.

### Color

Creatable with `New`.

- **Assign:** `RGBAssign`, `CMYKAssign`, `CMYAssign`, `GrayAssign`
  (0 to 255), `BWAssign`, `HSBAssign`, `HLSAssign`, `LabAssign`,
  `RegistrationAssign`, `CopyAssign`, `StringAssign`.
- **Convert:** `ConvertToRGB`, `ConvertToCMYK`, `ConvertToGray`,
  `ConvertToHSB`, `ConvertTo(cdrColor...)`.
- **Read:** `Type` (`cdrColorRGB`, `cdrColorCMYK`, `cdrColorGray`,
  `cdrColorHSB`, `cdrColorHLS`, `cdrColorLab`, `cdrColorSpot`,
  `cdrColorRegistration`), `RGBRed`, `RGBGreen`, `RGBBlue`, `RGBValue`,
  `CMYKCyan`, `CMYKMagenta`, `CMYKYellow`, `CMYKBlack` (all read and
  write), `Gray`, `HSBHue`, `HSBSaturation`, `HSBBrightness`,
  `HexValue`, `Name` (a spot colour's ink name; a palette colour's
  name), `IsSpot`, `IsCMYK`, `IsSame`.

### Palettes

- **`Application.Palettes`** (also a global): the palettes of the
  Palette Manager (built in and the user's), 1-based, by index or name,
  `Count`, `For Each`.
- **`Document.Palette`**: the drawing's own palette.
- **`Palette`:** `Name`, `ColorCount`, `Color(Index)` (1-based, the
  colour with its name), `Colors`, `FindColor(Name)`. On the document
  palette also `RemoveColor(Index)` and `AddColor(Color, [Index])`; the
  Palette Manager's palettes are read only.
- **`Document.AddColorsToDocPalette([AddBitmapColors], [MaxBitmapColors])`**:
  every colour the drawing's objects use joins the document palette after
  the colours already there; with `AddBitmapColors`, also the colours each
  picture uses most, up to `MaxBitmapColors` a picture (16 when left out).
- A spot colour a macro applies (`ApplyUniformFill`) whose ink the
  drawing does not have yet joins the drawing's ink list under its
  palette name, so exports print it on a plate of its own.

### Contours, outlines as objects, copies on a layer

- **`Shape.CreateContour(Direction, Offset, Steps, ..., FillColor)`:**
  a contour effect (`cdrContourToCenter` 0, `cdrContourInside` 1,
  `cdrContourOutside` 2; `Offset` in the document unit, mitred corners),
  stepping from the object's fill to `FillColor`. It gives back the
  effect, whose `Separate` turns it into plain objects; the object keeps
  its `StaticID`, so a macro tells it from the rings.
- **`Outline.ConvertToObject`:** a filled curve of the outline's shape
  and colour right above the object, which loses its outline (the same
  geometry as Object > Convert > Convert Outline to Object).
- **`CopyToLayer(Layer)`** on a shape, range or selection: copies on that
  layer, in the same place on the page.

### View, PDF settings, files

- **`ActiveWindow.ActiveView.Type`:** `cdrEnhancedViewWithOverprints` (5)
  turns View > Simulate Overprints on, another view type off.
- **`ActiveWindow.ActiveView.ToFitAllObjects`, `ToFitPage`,
  `ToFitSelection`:** View > Zoom To Fit, Zoom To Page and Zoom To
  Selection; `ActiveView.CopyVisibleArea` (also `Application.CopyVisibleArea`)
  puts what the window shows on the clipboard as a picture, as Edit >
  Copy Visible Area does. They take effect once the objects the macro
  made so far are in the drawing (#4020).
- **`LabelSize`** of a shape, a range or `ActiveSelection`: the label size
  of the dimensions among them, in points; `SetDimensionStyle` sets any
  setting of their style by the name it is saved with (#4026).
- **`Document.PDFSettings`:** `PublishRange` (`pdfWholeDocument` 0,
  `pdfCurrentPage` 1) chooses what `PublishToPDF` writes; `Load`, `Save`
  and `ShowDialog` of a named style succeed without changing anything, as
  the PDF always keeps spot inks and overprint.
- **`Dir(PathName)`:** a file's name when it exists, else ""; a `*` or `?`
  in the name gives the first match in its folder. `Dir` with no path is
  not available.
- **Queries** (`FindShapes(Query:=...)`): `@name`, `@type` and
  `@fill.type` compared with `=`, `<>`, or tested with
  `.StartsWith('...')`, `.EndsWith('...')`, `.Contains('...')`.
- Methods of the object model take **named arguments**
  (`CreateArtisticText(..., Font:="Arial", Size:=10)`).

### Constants

The enumerations macros use are globals with their numeric values.

Checked member by member against the published developer reference
(enumeration pages listing each member's value):
`cdrUnit` (including `cdrUnitQ` and `cdrUnitH`, both 0.25 mm),
`cdrReferencePoint`, `cdrShapeType`, `cdrFillType`, `cdrFilter` (every
member, `cdrWEBP`, added in a later version of the object model), `cdrImageType`,
`cdrEffectType`, `cdrAlignment`, `cdrFontLine`, `cdrFontCase`,
`cdrSegmentType`, `cdrOutlineType`, `cdrOutlineLineCaps`, `cdrMergeMode`,
`cdrTransparencyAppliedTo`, `cdrDistributeArea`, `cdrAlignDistributeH`,
`cdrAlignShapesTo`, and the members TraceDraw defines of
`cdrTextLanguage` and `cdrCursorShape`.

Checked against published type definitions, not the enumeration pages:
`cdrColorType`, `cdrTextType` and `cdrTriState`.

Not yet checked, with the values macros commonly assume:
`cdrFountainFillType`, `cdrOutlineLineJoin`, `cdrFlipAxes`,
`cdrAlignType` (`cdrAlignLeft` 1, `cdrAlignRight` 2, `cdrAlignHCenter`
3, `cdrAlignTop` 4, `cdrAlignBottom` 8, `cdrAlignVCenter` 12),
`cdrAlignDistributeV` (taken to mirror `cdrAlignDistributeH`: 1 top, 2
bottom, 3 centre, 4 to 6 spread those lines, 7 equal gaps),
`cdrNodeType`, `cdrPageOrientation`, `cdrExportRange`,
`cdrTransparencyType`, `cdrLensType`, `cdrViewType`,
`cdrAntiAliasingType`, `cdrImportMode`, `cdrFileVersion`,
`cdrCompressionType` and `cdrShapeLinkType`.

Method parameters carry the published names, so named arguments match;
checked for `CreateRectangle`, `CreateRectangle2`, `CreateEllipse2`,
`SetPosition`, `SetSize`, `SetSizeEx`, `Move`, `Rotate`, `Duplicate`,
`ApplyUniformFill`, `ApplyFountainFill`, `RGBAssign`, `CMYKAssign`,
`CopyAssign`, `ConvertToBitmapEx`, `Resample`, `FindShapes`, `Export`,
`ExportEx` and `ExportBitmap`. Trailing parameters TraceDraw has no use
for are accepted and ignored.

### Coverage from published macros

Four published macro projects (60 modules) were read only to count
which members they call; none of their code is in TraceDraw. The members
called three times or more, with what they do here (W works; N works with
no visible effect, because the feature it controls is a window mode or
does not exist; E raises an error that names the member; F belongs to
macro forms, not to this object model; R belongs to the VBA runtime or to
other libraries):

| Member | Uses | Here |
|---|---|---|
| Count, Item, Add, AddRange, RemoveAll, RemoveRange, Range, ReverseRange, All, Shapes, Layers, Pages | 195, 13, 99, 5, 66, 7, 5, 64, 53, 60, 19, 15 | W |
| Type, Name, Layer, Page, Delete, Duplicate, Activate | 173, 96, 43, 39, 7, 3, 16 | W |
| Fill, UniformColor, Fountain, Colors, ApplyUniformFill, CopyAssign | 105, 56, 22, 19, 3, 13 | W (fountain `Steps` set: E) |
| Outline, Width, Color, ScaleWithShape | 103, 31, 109, 10 | W (`MiterLimit` set: E) |
| CMYKCyan, CMYKMagenta, CMYKYellow, CMYKBlack, ConvertToRGB, ConvertToCMYK, ConvertToGray, Tint | 25 each, 10, 7, 3, 4 | W (`Tint` set on a non-spot colour: E) |
| Text, Story, Words, Range, Size, Bold, Italic, Font, LineSpacing, Overflow, IsArtisticText | 100, 12, 3, 5, 9, 9, 9, 3, 8, 4, 3 | W (`LanguageID`: E) |
| Bitmap, ResolutionX, ResolutionY, Mode, ConvertTo, Resample, ExternallyLinked, Resolution | 51, 12, 12, 7, 14, 5, 3, 4 | W |
| ConvertToBitmapEx, ConvertToCurves | 6, 4 | W |
| Bitmap.Trace, TraceSettings (Smoothing, CornerSmoothness, DetailLevelPercent, ColorMode, ColorCount, RemoveBackground, MergeAdjacentObjects, RemoveOverlap, GroupObjectsByColor, DeleteOriginalObject), Finish | issue #4537 | W: Finish traces the bitmap with the preset `cdrTrace*` names and the values set, as Image > Trace places it |
| ClipFrame, ClipFrameParent | 44, 8 | W |
| EnterEditMode, LeaveEditMode | 3, 3 | N |
| Effects, DropShadow, Separate, Clear | 14, 6, 7, 14 | W (a separated shadow loses its blur) |
| MergeMode | 6 | W for normal; others E |
| Transparency | 14 | W (uniform; other kinds read their type) |
| Curve, Nodes, SubPaths, FirstNode, LastNode, Selection, Area, Length | 11, 4, 6, 22, 4, 9, 7, 3 | W |
| CanHaveFill, CanHaveOutline | 19, 21 | W |
| Visible, Printable, Editable, IsSpecialLayer, Master, MasterPage, UnlockAllShapes | 14, 14, 14, 12, 7, 4, 6 | W |
| IsGuidesLayer, IsGridLayer | 6, 6 | W (always false: guides and grid are not layers) |
| CreateGuide, Guide | 7, 3 | W |
| PositionX, PositionY, SizeWidth, SizeHeight, Height, SetSize, GetSize, SetPosition, GetPosition, Rotate | 16, 16, 9, 9, 5, 7, 6, 5, 3, 4 | W |
| Unit, ReferencePoint, Units | 18, 13, 3 | W |
| ClearSelection, CreateSelection, AddToSelection, FindShapes, OrderBackOf, CreateRectangle2, ActiveLayer | 30, 8, 7, 6, 3, 3, 3 | W |
| OverprintFill, OverprintOutline | 6, 5 | W |
| Status, BeginProgress, Progress, EndProgress | 22, 9, 14, 9 | W (shown in the status line when the run ends) |
| BeginCommandGroup, EndCommandGroup, PreserveSelection, SaveSettings, RestoreSettings | 4, 4, 6, 3, 3 | W |
| ColorContext, DefaultColorContext, ColorEngine | 6, 3, 4 | W (profile names in use) |
| ActiveWindow, ActiveView, OriginX, OriginY | 4, 13, 3, 3 | W (the window's centre; ToFitAllObjects, ToFitPage, ToFitSelection); other view changes N |
| CorelScript, RedrawScreen | 5, 4 | N |
| Finish | 3 | W (exports and imports) |
| Paste, FrameWork, Close | 3, 3, 3 | E |
| PageWidth, PageHeight | 3, 3 | E (the options of a new document: `CreateDocumentEx` is E) |
| AddItem, SpecialEffect, Enabled, Caption, Show, SelText, ListIndex, List, ListCount, ControlTipText, SelLength, Value | | F |
| Number, Description, Kill, Date, Case, ToString | | R |

The constants they use (128 names) all exist, except five names the
projects define themselves and six enumeration names used only to
declare variables (`cdrShapeType`, `cdrColorType`, `cdrImageType`,
`cdrUnit`, `cdrTextType`, `cdrAntiAliasingType`).

The remaining rarer members follow the same rules:

- Works: `MoveToLayer`, `OrderIsInFrontOf`, `AddToClipFrame`
  (`CenterInContainer` true centres the contents first),
  `FindAnyOfType`, `SelectShapesAtPoint`, `ImportEx`, `DrawingOriginX`
  and `DrawingOriginY` (0: the origin is the page corner).
- Raise a named error: `GetUserClick`, `GetUserArea`, `DesktopLayer`,
  `UserAssignEx`, `PasteSpecial`, `StartShape`, `Fill.Pattern`,
  `GetPixelColor`, `Quit` (`VBE` works since #5175, see Application).

Two more published macro projects (#4315: a booklet set-up and a
batch maker of ID cards from a list) were checked the same way, without
running them. What they call now works too:

- `AlignRangeToPageCenter`, `AlignRangeToPage`, `AlignRangeToShape`,
  `AlignRangeToPoint`: the same as the `AlignTo...` members, which
  already move a range as a whole.
- `SetPositionEx(ReferencePoint, x, y)` and `BoundingBox` (a rectangle
  with `x`, `y`, `Width`, `Height`, `Left`, `Right`, `Top`, `Bottom`,
  `CenterX`, `CenterY`); `CreateRect`, `Layer.CreateRectangleRect`.
- `ShapeRange.OrderReverse`, `Page.SelectShapesFromRectangle` and
  `Layer.SelectShapesFromRectangle` (inside, or touching with `Touch`).
- `Page.TextFind(Text, CaseSensitive)` selects the first text object that
  holds the words (false when none does); `Page.TextReplace(Old, New,
  CaseSensitive, WholeWord)` replaces them in every text object of the
  page.
- `Page.GuidesLayer` and `Document.GuidesLayer` (the master page's,
  shown on every page): `CreateGuide`, `CreateGuideAngle`, and `Shapes`
  or `SelectableShapes.All` with `Count`, `Item` and `Delete`. The
  guidelines are still not a layer in `Layers` (`IsGuidesLayer` stays
  false there).
- `StructExportOptions` (`CreateStructExportOptions`): `Export` and
  `ExportEx` take its `SizeX`, `SizeY` (a width in pixels wins) and
  `ResolutionX`.
- `SourceFileVersion` (the object model's version) and `ClearUndoList`
  (no effect).
- `ScriptTools.GetFileBox(Filter, Title, Type, File, , Folder)` opens the
  system's file box (Type 1 saves) with the "Name (*.csv)|*.csv" filters
  and gives the path, "" for Cancel; `ScriptTools.GetFolder(Folder,
  Title)` picks a folder. The suite's other name for `ScriptTools` is an
  alias (below).

From the booklet imposition and badge macros of #4512:

- `GlobalUserData(Name, Index)` reads and sets values a macro keeps
  between runs (kept with the app's other macro settings), with
  `Exists`, `Delete` and `Set`.
- `GetVolumeInformation` (declared from kernel32) writes a stable serial
  number, made from the computer's and user's names, into its fourth
  argument, so licence checks that show or compare it go on.
- `List() = Split(...)` sets the whole array.
- `Document.MasterPage`: `SetSize` resizes every page, `ActiveLayer`,
  `CreateLayer` (a master layer, on every page), `Shapes` and
  `Layers("name")`; `Layers.Item` also finds master layers and retries
  without case.
- `Page.Next`, `Page.Previous` (Nothing at the ends) and `Page.Autofit`
  (the page takes the size of its drawing, which moves to the corner).
- Drawing, importing or pasting on another page's layer makes that page
  the active page, as `ActivePage` and `ActiveSelectionRange` then show.
- `ShapeRange.Group` of one object gives a group of one;
  `ShapeRange.All`; `Layer.FindShape` and `Layer.FindShapes`.
- `ObjectData("Name")` is the object's name.
- Queries take `@com.Layer.Name`, `@com.Layer.Master`,
  `@com.Layer.IsSpecialLayer`, the clip frame's `IsNull` (by its own
  name or the suite's alias; the `com.` prefix is optional) and a bare `!@prop`; a recursive find does not
  look inside a clip frame's own frame.
- `Document.Duplicate` opens a copy in a new tab and goes on there;
  `Document.Name = "..."` sets the tab's title (neither marks the drawing
  changed).
- `StructSaveAsOptions` and `StructImportOptions` with their
  `CreateStruct...` functions; `ImportEx` raises "File not found" at once
  when the file is missing.
- `WshShell.SpecialFolders()` with no argument gives the (empty)
  collection.
- File paths written with backslashes work on Linux and macOS when no
  file of that exact name exists.
- `Unload` asks the form's `UserForm_QueryClose` first (CloseMode 1),
  and a handler that sets Cancel keeps the form loaded.

Left to keeping going: `FitToFrame`, `ConvertToParagraph`,
`ConvertToArtistic`, `PrintSettings`, `PrintOut`, the export filter's
profile flags, and the Windows functions a licence check calls.

### Other names for members

Some members are called by other programs' names in macros. Those names
are not written in this repository (AGENTS.md rule 3): the object model
keeps the FNV-1a hashes of their lowercase spelling with the member each
stands for (`__member_alias` in `vg_model.js`), and the VBA runtime looks
a member the object lacks up there before raising error 438 (#2968: the
clip frame members).

### Not supported

- More than one drawing: `CreateDocument`, `OpenDocument`, and
  `Documents` beyond the active drawing.
- `Undo` and `Redo` inside a run, `Paste` and `PasteSpecial`.
- Window and interactive members: `GetUserClick`, `GetUserArea`,
  `FrameWork`, `Quit`, and the colour picker (`UserAssignEx`). `VBE`
  reaches only the running macro's own project, and not the code
  windows, references or other projects.
- Arrowheads: `StartArrow` and `EndArrow` read as nothing and setting
  them is ignored.
- The text's own language (`Story.LanguageID`), texture resolutions,
  fountain steps, a miter limit other than the renderer's, shadow merge
  modes other than normal.
- Fountain fills other than linear.
- Hatch and PostScript fills.
- Editing a curve built by a macro after it became an object
  (`AppendCurve`, `CreateNodes`).
- Segment types.
- Queries beyond `@name`, `@type` and `@fill.type`.
- Events.
- Export of the selection or of a range of pages: export writes the
  active page, and PDF writes every page.
- The view: `ActiveWindow.ActiveView` zooms to fit the objects, the page
  or the selection; `SetViewArea`, `SetViewPoint` and `Zoom` take calls
  without effect.

### Checks (`scripting::vg::tests`)

- Units, both ways:
  - `cdrMillimeter` and `cdrInch` lengths land in the drawing exactly;
  - a 2 x 1 inch rectangle reads back as 2 x 1.
- Reference points: `SetPosition(0, 0)` with `cdrBottomLeft` puts the
  lower left corner on the page origin.
- Collections:
  - `Item` is 1-based and takes names;
  - `For Each` sees every object;
  - `FindShapes` with `Recursive` finds objects inside groups;
  - a group's `Shapes` lists its children.
- Colours and outlines:
  - `Fill.UniformColor.RGBAssign` changes the fill;
  - CMYK components read back;
  - the outline width follows the unit.
- Text: the story's text, size, bold and alignment change the text
  object.
- Shaping: `Weld` replaces both objects with one curve; `Group` and
  `UngroupAll` keep every id unique, also when pages are added in the
  same run.
- Community-style macros:
  - resize the selection to 20 x 10 mm;
  - number every object with a text at its centre;
  - lay out a 3 x 3 grid;
  - replace a colour across the page, inside groups too;
  - export every page as PNG.
- Members published macros use (one test per area):
  - progress in the status line;
  - bitmap resolution, mode, resampling and conversion;
  - converting objects to bitmaps;
  - clip frame contents and parents;
  - effects with drop shadows, their merge mode and separating them;
  - guides;
  - fountain colours and transparency;
  - text words, ranges, overflow and line spacing;
  - curve areas and the Shape tool's node selection;
  - document settings, master page, layers, unlocking, view origin and
    colour profiles;
  - the named errors;
  - the constants they use.
## Language

The `tracedraw-vba` crate compiles VBA modules (`.bas`, `.cls`, `.frm`
code) to JavaScript that runs on the same engine as TraceDraw scripts,
over the same object model. This page covers the language; the object
model is documented with scripting.

### API

- `compile(&[Module]) -> Result<Program, CompileError>`: all modules of
  a project are compiled together so calls between modules resolve.
  `compile_with(&modules, &Options { host_names, form_controls })` also
  takes the host's global names and each form's control names, which
  are left to run time under `Option Explicit` instead of failing.
  `Module { name, kind: Standard | Class | Form | Document, source }`.
  A `CompileError` names the module and the VBA line.
- `RUNTIME_JS`: the VBA runtime (`__v`), evaluated once before the
  program.
- `entry_call(&program, module, proc)`: the JavaScript that runs one
  procedure. Run-time errors come back as
  `Run-time error 'n': description (Module.Proc, line l)`; `End` stops
  quietly.
- `list_macros(&modules)`: the public parameterless Subs of standard
  and document modules (not `Option Private Module`), the list a
  Macros dialog shows.
- `Program::vba_line(js_line)` maps a JavaScript line back to the
  module and VBA line.

### Host hooks

| Name | Use |
|---|---|
| `__host_msgbox(prompt, buttons, title)` | MsgBox; returns the button value (`vbOK` = 1 when missing) |
| `__host_inputbox(prompt, title, default)` | InputBox; returns the text |
| `__host_names` | host globals declared with `const`/`class`, so lowercase names still resolve |
| `fn.__params = ["x", ...]` | parameter names of a host method, needed for named arguments |
| `__host_form_create/show/hide/unload(form)` | forms; the host fills `form.__controls` |
| `form.__event(control, event, args)` | the host fires `Control_Event` handlers |
| `__host_setting(op, app, section, key, value)` | GetSetting, SaveSetting, DeleteSetting, GetAllSettings; without it settings last for the run |
| `__host_open(url)` | ShellExecute of a web or mail address; true when it was opened (without it, ShellExecute returns 2) |
| `__host_download(url, path)` | URLDownloadToFile (into `path`) and URLDownloadToCacheFile (`path` empty): the file written, or "" (without it, they fail) |
| `__host_fs(op, a, b, c)` | the file system for the file statements, file functions and FileSystemObject: `read`, `write` (`c` "1" appends), `exists` ("f", "d" or ""), `size`, `mtime`, `attr`, `list` (JSON of `{n, d, s}`), `kill` (wildcards; how many went), `mkdir`, `rmdir` (`b` "1": with its contents), `copy` (`c` "1" overwrites), `move`, `cwd`, `env`, `special`; a failure is "\u0001" and the VBA error number (without it, files are not available, error 445) |

### Supported

Case-insensitive names everywhere, type suffixes, `&H`/`&O`, date
literals, line continuation, `#If`/`#Const` (VBA7 and Win64 true),
`Option Explicit/Base/Compare/Private Module`, Dim/Static/Const/ReDim
Preserve/Erase, arrays with any bounds and up to many dimensions, UDTs
(value copies), Enums, Sub/Function/Property Get/Let/Set, ByRef (default)
and ByVal, Optional with defaults, IsMissing, ParamArray, named
arguments, If (block and single line), Select Case (`Is`, `To`, lists),
For/Next, For Each, Do/Loop in all forms, While/Wend, With (nested),
Exit, GoTo to labels and line numbers, On Error Resume Next / GoTo
label / GoTo 0, Resume, Resume Next, Resume label, Err object (Number,
Description, Source, Raise, Clear), End, Set and object identity (`Is`,
`Nothing`), TypeOf ... Is, `!` access, default members (host `Item`,
class `VB_UserMemId = 0`), class modules with properties, Me,
Class_Initialize, forms code-behind (UserForm_Initialize, control
events, Show/Hide/Unload, default instances), Debug.Print with `;` and
`,` zones, Mid statement, Variant operators with VBA coercion, Like,
banker's rounding for integer conversions.

Built-ins: string functions (Left, Mid, InStr, InStrRev, Replace,
Split, Join, Trim, StrComp, StrConv, Format, Space, String, Chr, Asc,
Val, Hex, Oct...), math (Abs, Int, Fix, Round, Sqr, Rnd with the VBA
generator, Randomize...), conversions (CInt, CLng, CDbl, CStr, CBool,
CDate, CCur, CVar...), tests (IsNumeric, IsDate, IsEmpty, IsNull,
IsArray, IsObject, VarType, TypeName), arrays (Array, LBound, UBound,
Filter), dates (Now, Date, Time, DateSerial, DateAdd, DateDiff,
DatePart, Year...Second, Weekday, MonthName, Timer), MsgBox, InputBox,
IIf, Choose, Switch, GetSetting, SaveSetting, DeleteSetting,
GetAllSettings, Collection, `CreateObject("Scripting.Dictionary")`
and the vb constants.

Files (#4315), through `__host_fs`, with paths relative to `CurDir`
(the user's documents folder until `ChDir`):

- Statements: `Open path For Input | Output | Append | Binary | Random
  As #n` (Access, Lock and Len are accepted), `Close` (some or all),
  `Print #` (as `Debug.Print`, numbers with their sign space and a space
  after), `Write #` (comma separated, text in quotes, `#TRUE#`, dates as
  `#yyyy-mm-dd#`), `Input #` (fields back as text, numbers or those
  values), `Line Input #`, `Kill` (wildcards), `MkDir`, `RmDir`,
  `ChDir`, `FileCopy`, `Name ... As`; `SetAttr` does nothing.
- Functions: `FreeFile`, `EOF`, `LOF`, `Loc`, `Input(n, #f)`,
  `FileLen`, `FileDateTime`, `GetAttr` (16 folder, 32 file, plus 1 read
  only), `CurDir`, `Environ(name)`, and `Dir(path, attributes)` with `*`
  and `?`, folders with `vbDirectory`, and `Dir()` for the next match.
- Text is read as UTF-8 when it is (or UTF-16 with its byte order
  mark), else in the Windows Western code page, and written in that code
  page when every character fits, else as UTF-8.
- `CreateObject("Scripting.FileSystemObject")` (and `New
  FileSystemObject`): `FileExists`, `FolderExists`, `GetFile`,
  `GetFolder` (`Files`, `SubFolders`, `Name`, `Path`, `Size`,
  `DateLastModified`, `ParentFolder`, `Copy`, `Move`, `Delete`),
  `OpenTextFile` (1 read, 2 write, 8 append; `ReadLine`, `ReadAll`,
  `Read`, `AtEndOfStream`, `Write`, `WriteLine`, `WriteBlankLines`,
  `Close`), `CreateTextFile`, `CreateFolder`, `CopyFile`, `CopyFolder`,
  `MoveFile`, `MoveFolder`, `DeleteFile`, `DeleteFolder`, `BuildPath`,
  `GetFileName`, `GetBaseName`, `GetExtensionName`,
  `GetParentFolderName`, `GetAbsolutePathName`, `GetTempName`,
  `GetSpecialFolder` (2: the temporary folder).
- `CreateObject("WScript.Shell")`: `SpecialFolders("Desktop")` and the
  other folders, `ExpandEnvironmentStrings`, `Popup` (a message box),
  `CurrentDirectory`; `Run` and `Exec` are not available.
  `CreateObject("WScript.Network")`: `UserName`, `ComputerName`,
  `UserDomain`.

### Keeping going

`Options::keep_going` (the Macro Manager's "Keep going past what
TraceDraw can't do", on unless turned off) compiles every statement so
that when it stops on something TraceDraw cannot do (error 445 "Not
supported", 438 a member the object lacks, 429 an object of another
program, 453 a Windows function, or a member the object model names as
not available), and no error handler of the procedure takes the error,
the statement is skipped and the macro goes on. "Object required"
errors (91, 424) that come after such a skip are skipped too, as they
follow from it. Any other error stops the macro as before. The skipped
steps are kept in `__v.skipped` (number, description, module,
procedure, line and how many times), and when the macro ends the app
lists them; a click on one opens the Macro Editor at its line.

### Not supported

These compile and fail at run time with error 445
`Not supported in TraceDraw: ...` (or 429 for objects):

- `Declare` and any Windows API call, except ShellExecute (declared
  under any name, `Alias "ShellExecuteA"` or `"ShellExecuteW"`): a web
  or mail address (`http://`, `https://`, `mailto:`) opens with the
  system, as macros do to show their maker's page, and it returns 42;
  anything else (a program, a file) is not opened and it returns 2,
  without an error (#2165). URLDownloadToFile and URLDownloadToCacheFile
  (`Alias "URLDownloadToFileA"`, `"URLDownloadToCacheFileA"` and the W
  forms) are also there: the app fetches the `http://`, `https://` or
  `file:` address (up to 64 MB, one minute), into the file the macro
  names or into a file of its own in the system's temporary folder
  whose path goes back into the buffer the macro passed, and they
  return 0; when nothing comes they return INET_E_DOWNLOAD_FAILURE
  (-2146697200), without an error (#2165).
- Binary file statements: Get, Put, Seek, Lock, Unlock, Width, and
  LSet and RSet.
- COM objects other than `Scripting.Dictionary`, `FileSystemObject`,
  `WScript.Shell` and `WScript.Network` (Excel, Word, Shell.Application...).
- GoSub/Return, On x GoTo/GoSub, AddressOf, Implements.
- RaiseEvent does nothing; WithEvents is ignored; Class_Terminate is
  not called.
- GoTo reaches labels in the same block, in the blocks around it and
  in the other branches of the same If; not labels inside a loop or a
  With from outside it.
- Named arguments to host methods need `__params`, otherwise error 448.
- Debug.Print does not add the leading space VBA prints before
  positive numbers; dates format as m/d/yyyy.

## Checks

- Given `For Each s In ActiveSelection.Shapes`, when it runs, then each
  selected shape is visited once (test `walks_the_selection...`).
- Given `On Error GoTo H` and a handler that fixes the divisor and calls
  `Resume`, then the failed statement runs again and succeeds.
- Given a host without files, when `Open "x" For Output As #1` runs,
  then the run stops with error 445 "Not supported in TraceDraw: files".
- Given lines written with `Print #` and `Write #`, when they are read
  with `Line Input #` and `Input #`, then the same text and values come
  back (tests `files.rs`, also `Dir` through a folder, `FileCopy`,
  `Name`, `Kill` and the FileSystemObject).
- Given keep going, when a macro calls a member the object lacks, makes
  an Excel object and uses it, then it goes on to the end and those
  three steps are listed; a division by zero still stops it, and an
  `On Error GoTo` handler still takes the error.
- Given `Tool.Place(label:="L", y:=2, x:=1)` with `__params`, then the
  host receives `(1, 2, "L")`.

## Macro files and forms

The `tracedraw-vba-project` crate (`crates/vba-project`) reads the files
VBA macros come in, so their code and forms can run in TraceDraw. It
follows the public MS-OVBA and MS-OFORMS specifications.

### Project files

- A compound file holding a VBA project (`.gms` files, and any file with
  a `VBA` storage containing a `dir` stream, at any depth) is read with
  `read_gms`. The project's root is the storage holding `VBA`. Project
  files saved by drawing suites start with a short header ("GMS", a
  version byte and a few fields, 18 bytes) before the compound file; it
  is skipped (`compound_part`).
- Exported module files (`.bas`, `.cls`, `.frm`) are UTF-8 when they are,
  else in the code page they were exported in, guessed from their bytes
  (Cyrillic, Central European, Greek and the others).
- Checked on four published macro projects (60 modules and their
  forms, Russian comments in code page 1251): the code read from each
  project file is the same, line by line, as the project's exported
  source files, and the form controls land where the form shows them
  (`cargo run -p tracedraw-vba-project --example compare -- file.gms
  folder`; `--example dump -- file.gms` prints the modules and the
  forms' controls).
- The `dir` stream and the modules' code are stored compressed (MS-OVBA
  2.4.1). The crate expands them and also compresses (`ovba::compress`),
  so it can write projects; both follow the chunk and copy token rules of
  the specification, including chunks stored as is.
- From the `dir` stream: the project name, its code page, its
  description and help file, the references (their names and library
  ids) and, for each module, its name (the Unicode name when given), its
  stream, the offset of its source in that stream, whether it is
  procedural, read only or private.
- Each module's code is the compressed text from that offset to the end
  of its stream, decoded in the project's code page (Western, Central
  European, Cyrillic, Greek, Turkish, Hebrew, Arabic, Baltic,
  Vietnamese, Thai, Japanese, Simplified and Traditional Chinese,
  Korean, UTF-8 and others; Western when the page is unknown). A module
  whose source offset is at the end of its stream was saved as compiled
  code only: it comes back with `has_source` false, empty code and a
  warning ("saved as compiled code only, without its source"), and
  `Project::modules_without_source` lists it.
- The PROJECT stream gives each module's kind: `Module=` standard,
  `Class=` class, `BaseClass=` form, `Document=` the host document's
  module. Without it, procedural modules are standard and the others
  classes.
- Protection: the `CMG`, `DPB` and `GC` values are unscrambled (MS-OVBA
  2.4.3). A password (DPB holding more than its single zero byte), a
  project locked for viewing (GC zero) or the protection state's user
  bit set `Project::protected`, with the details in `protection`. The
  code of a protected project is stored in the clear and is read like
  any other.
- `Module::macros` lists a standard module's subs without arguments
  (public or without a scope): what runs as a macro.
  `Project::macros` lists them for the whole project as (module, sub).

### Exported module files

- `read_files` takes files and folders, `read_named` (file name, bytes)
  pairs (for the browser, which has no folders). A folder stands for the
  `.bas`, `.cls`, `.frm` and `.frx` files in it; a compound file among
  the files adds its modules.
- `.bas`: a standard module. `.cls`: a class, its `VERSION 1.0 CLASS`
  header and `BEGIN`/`END` block skipped. `.frm`: a form; its header of
  `Begin`/`End` blocks gives the form's caption and size (`ClientWidth`,
  `ClientHeight` in twips), and for classic forms its controls with
  their position, size, caption, text, colours (`&H...&`), fonts
  (`BeginProperty Font`), enabled, visible, tab order and the rest. A
  forms library form names its controls' file in `OleObjectBlob =
  "name.frx":offset`; the `.frx` file is a compound file holding the
  designer streams, read like a project's form. Without it the form
  keeps its header and the project warns.
- The module name is its `Attribute VB_Name`, else the form block's
  name, else the file name. Text is UTF-8 when it is, else the project's
  code page.

### Forms

- A form's designer storage sits next to `VBA` under the form module's
  stream name. Its `\x03VBFrame` text gives the caption and size; its
  `f` stream the form's own properties (caption, displayed size, back
  and fore colours, font, picture, enabled) and the list of controls,
  with each control's name, id, position (HIMETRIC, read as points),
  tab index, tag, tip, control and row sources, visible, tab stop,
  default and cancel; its `o` stream each control's properties one
  after the other, as many bytes as the control's site gives.
- Control kinds come from the class cache index (MS-OFORMS 2.4.1) or the
  class table's class id: label, text box, command button, check box,
  option button, toggle button, combo box, list box (these six share a
  structure whose display style picks the kind), frame, multi-page,
  page, image, spin button, scroll bar and tab strip. Others are kept as
  `Other(index)`.
- Read per kind: captions, values, group names, sizes, colours, fonts
  (TextProps and standard fonts), enabled, locked, multi-line, word
  wrap, password character, accelerator, maximum length, list style,
  column count, the minimum, maximum, position, steps and orientation
  of spin buttons and scroll bars, the tab captions of tab strips, and
  pictures as their stored bytes.
- A frame or a multi-page keeps its controls (a multi-page its pages,
  each with its own controls) in a storage `i<ID>` (two or more digits)
  under its container; they become the control's `children`.
- Every read is bounds checked: a damaged form keeps what could be read
  and lists the rest in `warnings`, never failing the project.
- `Form::raw` keeps the designer streams as stored, so a form is
  written back unchanged.

### Writing

- `export_module` and `export_project` give `.bas` files, `.cls` files
  (with the class header) and `.frm` files with their `.frx` (the
  designer streams as stored, or written from the form's model), in the
  project's code page with CRLF line ends; an `Attribute VB_Name` line is
  added when the code has none.
- `write_gms` writes a compound file with the VBA project storage:
  every module's code compressed at offset 0 with no compiled code (the
  `_VBA_PROJECT` header's version 0xFFFF, so a host compiles the code
  when it loads it), the `dir`, PROJECT (with the protection values) and
  `PROJECTwm` streams, and the forms' designer storages.

### Limits

- Compiled code (p-code) is not read: a module saved without its source
  has no code to run.
- Forms: the binary layouts were built from the specification and
  checked against forms this crate writes; unusual properties (mouse
  icons, list column widths, multi-page transition effects, tab strip
  tooltips and tags) are skipped, and pictures are kept as bytes in the
  format they were stored in.
- References are names and library ids only; the libraries themselves
  are not loaded.

### Checks (tests in `crates/vba-project`)

- The specification's example without copy tokens expands and compresses
  to the same bytes; a run of 73 bytes is one literal and one copy
  token; text and incompressible noise over several chunks go round
  trip; damaged containers are errors (`ovba::tests`).
- `dir` records with a Cyrillic code page give the names, offsets and
  kinds; a record running past the end is an error (`dir::tests`).
- Scrambled protection values come back for any seed; the module kinds
  and the password, locked and user protection states go round trip
  through a PROJECT stream (`project_stream::tests`).
- A form written with a label, text boxes (one multi-line with
  non-Latin text), a check box, an option button in a group and a
  button reads back with captions, values, positions, sizes, fonts,
  enabled states and group names; a frame's controls in its own storage
  become its children; cut or garbled streams leave warnings, not
  panics (`forms::tests`).
- Classic and forms library `.frm` headers, `.cls` and `.bas` files are
  read (`frm::tests`).
- A project laid out as a host saves it (compiled code before the
  source, references, a document module, a module saved without its
  source, a form) gives its modules, kinds, macros, references and form;
  protection is read while the code stays readable; a Japanese project
  in Shift-JIS keeps its names and code; files that are not projects or
  are damaged give errors, never panics; projects go round trip through
  `write_gms`, through exported module files and through a folder
  (`tests`).

## VBA macros in the app

Macro projects written for other drawing suites load and run in the
desktop app (`apps/tracedraw/src/macros.rs`, `scripting/vba_run.rs`,
`ui/macros_ui.rs`). The browser build has no threads to run them on:
there every macro command (Macro Manager, Run Macro, Macro Editor, Load
Macro Project, a macro in the menu) opens a message that macros run in
the desktop version, with OK and a button to the desktop downloads.

### Running macros

- A macro runs on a worker thread of its own, on a copy of the drawing
  taken when it starts; the app keeps drawing and stays responsive.
- What it changes reaches the drawing at every pause (a message, an
  input box, a form waiting for the user) and when it ends, so a
  macro's changes show while its form is up. All of one run is one
  undo step named "Macro"; if the user edits the drawing during a pause,
  later changes start a new step. Each form event starts from the
  drawing as it is then, so the macro sees the user's edits.
- MsgBox is a modal message box with the style's buttons (OK, OK and
  Cancel, Abort Retry Ignore, Yes No Cancel, Yes No, Retry Cancel), its
  icon (critical, question, exclamation, information) and its default
  button (vbDefaultButton2 to 4), and returns vbOK (1) to vbNo (7).
  Enter picks the default button; Esc and the close box answer Cancel
  when there is one and OK for a lone OK; Yes No and Abort Retry Ignore
  must be answered with a button. The title is "TraceDraw" when the
  macro gives none.
- InputBox shows the prompt, a text field with the default, OK and
  Cancel; Cancel, Esc and the close box return "".
- Debug.Print lines go to the Scripts panel's output.
- While a macro runs, after a moment a notice at the bottom says so with
  a Stop button. Stop, Esc (with no message or modal form open) and
  Tools > Macros > Stop Macro end it at its next statement (a loop
  checks every 256 statements), also while it waits for a message or a
  form. What it changed until then stays, as one undo step, and the
  status line says it was stopped.
- A run-time error stops the run and opens "Run-time error 'n':" with
  the description and "Module m, procedure p, line l" (the VBA line).
  Debug opens the Macro Editor on that line; End closes the box. A
  compile error opens the same box with the module and line.
- Only one macro runs at a time; Run is greyed while one does.
- Settings a macro saves with SaveSetting are kept in
  `settings.json` in the macros folder and read back with GetSetting in
  later runs. `GMSManager.UserGMSPath` is the macros folder.

### Forms on screen

- A form shown with `Show` (modal by default, or `vbModeless`) opens as
  a window over the app with the form's caption and inside size (points
  at 96 dots per inch), back colour, picture and font. A modal form
  blocks the rest of the app until it is hidden or unloaded; a modeless
  one leaves the app usable and its events run while the macro's
  procedure has returned.
- Controls are drawn at their designed places, inside frames and
  multi-page pages, with caption, text, colours and font: labels, text
  boxes (one line or several, password character, maximum length,
  locked), command buttons (the Default button has a blue frame),
  check boxes, option buttons (one per group: same group name, or same
  container), toggle buttons, combo boxes (a drop-down list, or a text
  with a list), list boxes (one choice, several, columns), frames,
  multi-pages and tab strips (the tabs switch pages), images, spin
  buttons and scroll bars. Unknown controls show as an empty box.
- Every property the macro reads or sets goes to the window at once:
  Caption, Value, Text, Enabled, Visible, Locked, Left, Top, Width,
  Height, colours, Font, ListIndex, List, Column, Selected,
  ListCount, Tag, ControlTipText and the rest (`macro_forms.rs`), and
  AddItem, RemoveItem, Clear and SetFocus.
- Events: Click, DblClick, Change, AfterUpdate (a text box left after
  typing), Enter and Exit (focus), KeyDown, KeyUp and KeyPress (a text
  box), SpinUp and SpinDown, Scroll; on the form Click, DblClick,
  Initialize (created), Activate (shown), QueryClose and Terminate.
  Setting a value from the macro fires Change (and Click for check and
  option boxes and lists) as VBA does.
- Enter clicks the form's Default button and Esc its Cancel button
  (outside a text box of several lines).
- `Me.Hide` hides the form and returns from a modal `Show`; `Unload Me`
  removes it, and the code after it still reads and sets the form's
  controls, as in VBA (#2165). Code in `UserForm_Initialize` that names
  its own form (`CropForm.ctrlUnits.AddItem`, `CropForm.ctrlLength = 5`
  for its default property) reaches the instance being made. Drop-down
  lists take `ListWidth`, `ListRows` and `DropButtonStyle` (not drawn). An image control's `Picture` takes `LoadPicture(path)` and shows that file (PNG, JPEG, GIF, BMP); `LoadPicture("")` clears it. The close box asks the macro through
  `UserForm_QueryClose` (CloseMode vbFormControlMenu); setting Cancel
  keeps the form, otherwise it unloads.
- Forms still open when a run ends or is stopped are closed.

### Macro Manager

- Tools > Macros > Macro Manager opens a docker (also in Window >
  Panels) with the loaded projects as a tree: each project, its modules
  with their kind (module, class, form, document), and each module's
  macros (public Subs without arguments).
- A padlock marks a password-protected project (its code is still
  read) and modules saved without their code, which cannot run. A
  `.gms` whose code is stored packed or encrypted by its maker (no
  project after its header) is not loaded, and the message says it is a
  protected macro file (#2165).
- Load... (Tools > Macros > Load Macro Project...) takes a `.gms`
  project, or `.bas`, `.cls` and `.frm` modules (the `.frx` beside a
  `.frm` comes along) that become one project. A copy is kept in the
  `macros` folder of the settings folder, and every copy there loads
  again at start-up. A project of the same name replaces the earlier
  copy.
- Run (or a double click on a macro) runs it; Edit opens the editor at
  the module or the macro; Rename renames the project and its copy;
  Unload removes it and deletes its copy; Export writes the chosen
  module as `.bas`, `.cls` or `.frm` with its `.frx`, or the chosen
  project as a `.gms` file.
- Before a project's first run in a session, its warnings are shown
  with Run Anyway and Cancel; they never block. They come from reading
  the code: Windows functions (`Declare`), file statements (Open, Kill,
  FileCopy, Dir...), Shell, objects other than `Scripting.Dictionary`
  given to CreateObject, modules without code, and protection. A "!"
  beside the project shows them too.
- Tools > Macros > Run Macro... (Alt+Shift+F8; Alt+F8 stays the Transformations panel's Rotate) lists every macro of every
  project as "Project > Module.Macro" with a search field; Run, Edit,
  Cancel; Enter runs the chosen one.
- Tools > Macros also lists each project as a submenu of its macros.
  These are commands: Options > Customization > Commands has them under
  the Macros category (and under Tools), so each macro can get a
  shortcut key. The app has no toolbar editing for any command, so
  macros cannot be added to toolbars.

### Macro Editor

- Tools > Macros > Macro Editor... (Alt+F11) opens a window on the
  chosen project (the first one, or a new "Macros" project with a sample
  module when none is loaded): the modules on the left, the code on
  the right with line numbers and VBA colouring (keywords, comments,
  strings).
- Save (Ctrl+S) puts the code back into the module, writes the project
  copy and compiles the project: "Saved. No compile errors." or the
  compile error with its module and line, where the caret goes.
  Switching modules or closing the window saves first.
- Run Sub (F5) runs the Sub the caret is in, after saving.
- Find with Find Next searches from the caret's line on, then from the
  top, case-insensitively, and selects the line found.
- The Scripts panel has a JavaScript / VBA switch: in VBA, Run runs the
  first Sub without arguments of the snippet (or the lines as the body of
  one) as a macro, with its messages, forms and output; Load and Save use
  `.bas` files. The debugger works on JavaScript only.

### Converting macros

The Macro Editor helps move a project written for another drawing suite
over to TraceDraw (`macro_convert.rs`, `scripting/vg_catalog.rs`,
`tracedraw_vba::convert`). A row under its toolbar holds VBA and
JavaScript tabs, Compatibility and Fix.

- **Compatibility** checks the project and shows a panel on the right:
  each macro (and each other procedure with something to report) with a
  dot, green when it runs as it is, yellow when something in it does
  nothing here or may not exist here, red when something in it is not
  available; then every issue with its module and line. A click on a
  macro or an issue opens that module at that line. What is checked:
  - every member named after a dot, against the object model read from
    `vg_model.js`: members that raise "is not available" are red (with
    the model's reason), members with an empty body are yellow ("does
    nothing here"), members in neither the model, the VBA runtime, the
    forms nor the project's own declarations are yellow ("may stop with
    error 438"), and other names of members (`__member_alias`) are
    yellow with the member's name;
  - statements the runtime cannot run (file statements, GoSub, On ...
    GoTo), `Declare` of Windows functions other than ShellExecute and
    URLDownloadToFile, `CreateObject` of anything but
    `Scripting.Dictionary` and `VBA.Collection`, and Shell: red;
  - a module that does not compile or was saved without its code: red.
  Loading a project (Load in the Macro Manager or Tools > Macros > Load
  Macro Project) opens the editor on it with this panel.
- **Fix** saves the editor, then changes the code and saves the project
  again: other names of members become the member's name; a red member
  or statement on a line of its own is commented out as
  `' TODO: <reason>: <the statement>`; one inside a block line (If ...
  Then, a loop, Set, a line with `:`) or a red `Declare` gets a
  `' TODO: <reason>` line above it instead. If the commented code would
  not compile, only the notes are added. Fixing again adds nothing new.
  The message line counts the names changed, lines commented out and
  notes added.
- **JavaScript** writes the project as plain JavaScript on the same
  object model (the first time the tab opens, and with Convert Again):
  - It starts with `// TraceDraw macro object model`, a comment naming
    the project, and `// Run: <first macro>`; then the VBA constants it
    uses (`const vbYes = 6;`) and each module in turn, with the VBA's
    whole-line comments kept above the statements they precede.
  - Procedures become functions (Functions return `result`); variables
    get `let` with VBA's default for their type (Dim inside a block is
    declared at the procedure's top; names assigned without Dim get a
    `let` too); fixed arrays become JavaScript arrays (`Dim a(3)`: 4
    items); user types become functions returning an object; enums and
    constants become `const`; class modules become classes (fields set
    in the constructor, which calls `Class_Initialize`, Property Get/Let
    as getters and setters).
  - Members take the model's spelling; a property given an index reads
    its item (`ActivePage.Shapes(i)` is `ActivePage.Shapes.Item(i)`);
    named arguments go to the parameter's place; `&` becomes `+` (with
    `String()` when neither side is text), `\` `Math.trunc(a / b)`,
    `Mod` `%`, `^` `**`, `=` `==`, `<>` `!=`, `Is` `===`; For Each is
    `for (x of ...)`, Select Case an if chain on `sel`, With a block with
    `const it`, Debug.Print `Debug.Print(...)`, `IIf` a `?:`, `Array()`
    a literal. VBA's library functions keep their names (`Left`, `Mid`,
    `UCase`, `MsgBox`...); those JavaScript uses are `VbArray`,
    `VbString`, `VbDate` and `ErrorText`.
  - What does not carry over becomes a `// TODO:` line: forms and their
    events (they stay in the VBA project), GoTo, On Error and Resume,
    Static, Windows functions, ByRef parameters the procedure changes,
    the Mid statement, RaiseEvent, Load and Unload.
  - The tab's text can be edited. Run (with the function chosen beside
    it) runs it as a macro: on the worker thread, one undo step, its
    messages, Debug.Print to the Scripts panel's output, errors there
    too; loops check for Stop. Save .js... saves it; Open in Scripts
    Panel puts it in the Scripts panel (JavaScript) with its `// Run:`
    line naming the chosen function.
- The Scripts panel runs a JavaScript script whose first line is
  `// TraceDraw macro object model` as a macro the same way: the
  function its `// Run:` line names, else its first function without
  parameters, else the message that there is nothing to run.

### Checks (tests in `macros.rs` and `ui/macros_ui.rs`)

- Given a macro that keeps a count in `GlobalUserData`, reads the volume
  serial, splits into `parts()`, resizes the master page, walks pages,
  draws on page 2, names through ObjectData, groups one object, queries,
  fits the page, imports a missing file, then duplicates and renames the
  document, then each step prints what VBA would and a second tab named
  "Badges" opens (#4512).
- `Unload` of a loaded form fires QueryClose with CloseMode 1; Cancel
  keeps it, the next Unload goes through (#4512).
- Given a macro that asks with MsgBox (vbYesNo + vbQuestion, title
  "Ask") and InputBox, when the test answers Yes and "Frame", then the
  box shows style 36 and the default text, the rectangle it draws is
  named "Frame", Debug.Print reaches the output, and one undo removes
  the whole run.
- Given a form with a text box and an OK button whose Click draws an
  ellipse named after the text box and unloads the form, when the user
  types "Round" and clicks OK, then UserForm_Initialize has set the
  caption, the ellipse is named "Round" and the macro goes on after
  `Show`.
- A division by zero on line 3 of module Main gives error 11 at Main,
  line 3; an endless loop ends with Stop and the status names it.
- A project written with `write_gms`, loaded from that file, runs and
  counts the page's objects.
- Loading keeps a copy that a new session loads again; Rename renames
  it; Unload deletes it.
- Warnings name the Windows function and the object of another program,
  and leave `Scripting.Dictionary` out.
- MsgBox styles give the right buttons, answers, default button and
  Esc answer.

