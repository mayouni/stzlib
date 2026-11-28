# Dynamic Pivot Table Display System
# This system provides a configurable and automatically adjusting
# display framework for pivot tables with interdependent dimensions

# 1. CORE CONFIGURATION CLASS
# ===========================

# Measures a two-dimension pivot table and computes the width of every column, the layout a console renderer draws from.
#
# It is built from the pivot as a list of rows: a header row (the row labels, one dim1|dim2 header
# per data column, the total label), the data rows and a row of totals. It measures the content into
# aContentDimensions, then turns measures and settings into aCalculatedLayout; both are attributes
# you read directly. The settings are in aSettings (MinCellWidth, MaxCellWidth, MaxHeaderWidth,
# DefaultPadding, CellGrowthRatio and others), and SetSetting recomputes after each change. Known
# limits: it needs exactly two column dimensions, and today the width of a data column ignores its
# content, which the warnings on CalculateLayout and MeasureContentDimensions explain.
#
#   receiver   o1 = new TableDisplayConfig([ [ "Dept", "2024|Q1", "2024|Q2", "Total" ], [ "Sales",
#              100, 200, 300 ], [ "Support", 50, 60, 110 ], [ "Total", 150, 260, 410 ] ], [ "Dept"
#              ], [ "Year", "Quarter" ], "Total")
#   example    ? @@( o1.GetUniqueColumnDimensionValues() )
#              #--> [ [ "2024" ], [ "Q1", "Q2" ] ]
#              ? @@( o1.aCalculatedLayout[:RowLabelWidths] )
#              #--> [ 11 ]
#              ? o1.aCalculatedLayout[:TotalColumnWidth]
#              #--> 8
#              o1.SetSetting(:MinCellWidth, 8)
#              ? o1.aSettings[:MinCellWidth]
#              #--> 8
#   see        TableRenderer, TableConfigManager, TableThemeManager, stzPivotTable
Class TableDisplayConfig
    
    # Container for all configuration and dynamic calculations
    
    # Basic display settings
    aSettings = [
        :MinCellWidth         = 5,    # Minimum width for any cell
        :MaxCellWidth         = 20,   # Maximum width for data cells
        :MaxHeaderWidth       = 30,   # Maximum width for header cells
        :DefaultPadding       = 1,    # Default cell padding (both sides)
        :CellGrowthRatio      = 1.2,  # How much larger than content cells should be
        :RowLabelGrowthRatio  = 1.5,  # How much extra space for row labels vs content
        :TotalLabelOffset     = 5,    # Offset for total labels
        :EmptyRowHeight       = 1,    # Height of empty separator rows
        :HeaderTopPadding     = 1,    # Space before headers
        :OuterPadding         = 1,    # Padding outside table edges
        :MaxTableWidth        = 120,  # Maximum total table width (0 = no limit)
        :AutoAdjustWidths     = 1, # Whether to dynamically adjust widths
        :BalanceColumns       = 1, # Whether to balance column widths
        :ExpandToContent      = 1  # Whether cells expand to fit content
    ]
    
    # Content-specific measurements (calculated dynamically)
    aContentDimensions = [
        :RowLabels         = [],   # Width measurements for row labels
        :ColumnDimValues   = [],   # Lists of dimension values for columns
        :ColumnHeaders     = [],   # Width measurements for column headers
        :DataCells         = [],   # Width measurements for data cells
        :TotalLabels       = [],   # Width measurements for total labels
        :TotalCells        = []    # Width measurements for total cells
    ]
    
    # Final calculated dimensions (used for rendering)
    aCalculatedLayout = [
        :RowLabelWidths      = [],   # Final widths for row label columns
        :DataColumnWidths    = [],   # Final widths for data columns (by dimension)
        :TotalColumnWidth    = 0,    # Final width for total column
        :RowLabelSectionWidth = 0,   # Total width of row label section
        :TableWidth          = 0,    # Total width of entire table
        :LeftPadding         = 0,    # Left padding for entire table
        :HeaderRowHeight     = 0,    # Height of header rows
        :BorderWidthOffsets  = []    # Offsets for border positioning
    ]
    
    # Separators and decorators
    aDecorators = [
        :RowLabelSeparator   = " | ", # Separator between row labels
        :CellSeparator       = " │ ", # Separator between cells
        :BorderChars = [
            :TopLeft       = "╭",
            :TopRight      = "╮",
            :BottomLeft    = "╰", 
            :BottomRight   = "╯",
            :Horizontal    = "─",
            :Vertical      = "│",
            :Cross         = "┼",
            :TeeDown       = "┬",
            :TeeUp         = "┴",
            :TeeRight      = "├",
            :TeeLeft       = "┤"
        ]
    ]
    
    # Data/formatting references
    aPivotData = []        # Reference to pivot table data
    aRowLabels = []        # Row dimension labels
    aColLabels = []        # Column dimension labels
    cTotalLabel = ""       # Label used for totals
    bShowTotalRow = 1   # Whether to show totals row
    bShowTotalColumn = 1 # Whether to show totals column
    
    # Builds the layout of a console pivot table from its data: measures the content, then computes every width.
    #
    #   aPivotTable   the pivot as a list of rows: a header row (the row labels, then one header per
    #                 data column holding the two column values joined by a vertical bar, such as
    #                 2024 then Q1, then the total label), the data rows, and a last row of totals
    #   aRowDims      the names of the row dimensions
    #   aColDims      the names of the two column dimensions
    #   cTotalLbl     the label of the total column and of the total row
    #   returns       nothing; the object is built
    #   note          the measures land in aContentDimensions and the final widths in
    #                 aCalculatedLayout, two attributes you can read
    #   warning       it needs exactly two column dimensions: one raises error R2, an empty pivot
    #                 raises it too, and a third is ignored
    #   see           MeasureContentDimensions, CalculateLayout
    #@ aka  Initialize with pivot table data
    func init(aPivotTable, aRowDims, aColDims, cTotalLbl)
        aPivotData = aPivotTable
        aRowLabels = aRowDims
        aColLabels = aColDims
        cTotalLabel = cTotalLbl
        
        # Perform initial measurements
        MeasureContentDimensions()
        CalculateLayout()
        return self
    
    # Measures the natural width of the row labels, column headers, data cells and totals, and stores them in aContentDimensions.
    #
    #   returns    nothing
    #   warning    the width kept for a data column is that of the LAST data row, not the widest: a
    #              column holding 20 and then 2 is stored as 1 wide; the test that should keep the
    #              maximum asks whether a number is a hashlist, which is always false
    #   see        CalculateLayout, Recalculate
    #@ aka  1. Measure all content to determine natural sizes
    func MeasureContentDimensions()
        aContentDimensions[:RowLabels] = []
        aContentDimensions[:ColumnDimValues] = []
        aContentDimensions[:ColumnHeaders] = []
        aContentDimensions[:DataCells] = []
        aContentDimensions[:TotalLabels] = []
        aContentDimensions[:TotalCells] = []
        
        # 1.1 Analyze row labels
        _nRowLabelsLen_2 = len(aRowLabels)
        for i = 1 to _nRowLabelsLen_2
            _cLabel_ = aRowLabels[i]
            _nWidth_ = StzLen(_cLabel_)
            
            # Find max width of actual data in this column
            _nMaxDataWidth_ = _nWidth_
            _nPivotDataLen_5 = len(aPivotData)
            for r = 2 to _nPivotDataLen_5
                _nValueWidth_ = StzLen(aPivotData[r][i])
                if _nValueWidth_ > _nMaxDataWidth_
                    _nMaxDataWidth_ = _nValueWidth_
                ok
            next
            
            # Store both label width and max content width
            add(aContentDimensions[:RowLabels], [
                :label = _cLabel_,
                :labelWidth = _nWidth_,
                :maxContentWidth = _nMaxDataWidth_,
                :finalWidth = 0  # Will be calculated later
            ])
        next
        
        # 1.2 Extract and measure column dimension values
        _aColumnValues_ = GetUniqueColumnDimensionValues()
        aContentDimensions[:ColumnDimValues] = _aColumnValues_
        
        # 1.3 Measure column headers
        _aColumnHeaders_ = []
        _nColLabelsLen_ = len(aColLabels)
        for i = 1 to _nColLabelsLen_
            _cLabel_ = aColLabels[i]
            _nWidth_ = StzLen(_cLabel_)
            
            # For each value in this dimension, measure width
            _aColumnValuesi1_ = _aColumnValues_[i]
            _nColumnValuesi1Len_ = len(_aColumnValuesi1_)
            for _iLoopColumnValuesi1_ = 1 to _nColumnValuesi1Len_
            	_cValue_ = _aColumnValuesi1_[_iLoopColumnValuesi1_]
                _nValueWidth_ = StzLen(_cValue_)
                if _nValueWidth_ > _nWidth_
                    _nWidth_ = _nValueWidth_
                ok
            next
            
            add(_aColumnHeaders_, [
                :label = _cLabel_,
                :width = _nWidth_
            ])
        next
        aContentDimensions[:ColumnHeaders] = _aColumnHeaders_
        
        # 1.4 Measure data cells
        # Create a map to store maximum width for each column combination
        _aDataWidths_ = []
        
        # Process all data rows
        _nPivotDataLen_4 = len(aPivotData)
        for r = 2 to _nPivotDataLen_4 - 1  # Skip header and total rows
            _nPivotData1Len_4 = len(aPivotData[1])
            for c = len(aRowLabels) + 1 to _nPivotData1Len_4 - 1  # Skip row labels and total column
                _cHeader_ = aPivotData[1][c]
                if _cHeader_ = cTotalLabel  # Skip total columns
                    loop
                ok
                
                # Get the cell value and measure it
                _cValue_ = "" + aPivotData[r][c]
                _nWidth_ = StzLen(_cValue_)
                
                # Store in our map with the header as key
                if _nWidth_ > 0  # Only store non-empty cells
                    if !@IsHashList(_aDataWidths_[_cHeader_])
                        _aDataWidths_[_cHeader_] = 0
                    ok
                    
                    if _nWidth_ > _aDataWidths_[_cHeader_]
                        _aDataWidths_[_cHeader_] = _nWidth_
                    ok
                ok
            next
        next
        
        aContentDimensions[:DataCells] = _aDataWidths_
        
        # 1.5 Measure total labels and cells
        _nTotalLabelWidth_ = StzLen(cTotalLabel)
        aContentDimensions[:TotalLabels] = [
            :label = cTotalLabel,
            :width = _nTotalLabelWidth_
        ]
        
        # Measure total cells (rightmost column)
        _nMaxTotalWidth_ = 0
        if bShowTotalColumn
            _nPivotDataLen_3 = len(aPivotData)
            for r = 2 to _nPivotDataLen_3
                _nCol_ = len(aPivotData[r])
                _cValue_ = "" + aPivotData[r][_nCol_]
                _nWidth_ = StzLen(_cValue_)
                
                if _nWidth_ > _nMaxTotalWidth_
                    _nMaxTotalWidth_ = _nWidth_
                ok
            next
        ok
        
        aContentDimensions[:TotalCells] = [
            :width = _nMaxTotalWidth_
        ]
    
    # Returns the distinct values of each column dimension, read from the two-part headers of the pivot.
    #
    #   returns    a list with one list of text per column dimension, in the order of first
    #              appearance
    #   see        MeasureContentDimensions, GetDimensionGroupWidth
    #@ aka  Helper: Get unique values for each column dimension
    func GetUniqueColumnDimensionValues()
        _aResult_ = []
        _nColLabelCount_ = len(aColLabels)
        
        # Initialize arrays for each dimension
        for i = 1 to _nColLabelCount_
            _aResult_ + []
        next
        
        # Extract unique values for each column dimension
        for i = 1 to _nColLabelCount_
            _aUnique_ = []
            _nPivotDataLen_2 = len(aPivotData)
            for r = 2 to _nPivotDataLen_2
                _nPivotData1Len_3 = len(aPivotData[1])
                for c = len(aRowLabels) + 1 to _nPivotData1Len_3
                    _cHeader_ = aPivotData[1][c]
                    if _cHeader_ = cTotalLabel
                        loop
                    ok
                    
                    _aParts_ = ring_split(_cHeader_, "|")
                    if len(_aParts_) >= i and not find(_aUnique_, _aParts_[i])
                        _aUnique_ + _aParts_[i]
                    ok
                next
            next
            _aResult_[i] = _aUnique_
        next
        
        return _aResult_
    
    # Computes the final widths from the measures and the settings, and stores them in aCalculatedLayout.
    #
    #   returns    nothing
    #   warning    the measured data-cell widths are never used: each data column gets the
    #              MinCellWidth setting grown by CellGrowthRatio plus padding, however wide its
    #              content, because the lookup asks whether a number is a hashlist; row labels and
    #              the total column do use their measures
    #   see        MeasureContentDimensions, Recalculate, SetSetting
    #@ aka  2. Calculate final layout dimensions based on content and settings
    func CalculateLayout()
        # 2.1 Calculate row label widths
        _aFinalRowWidths_ = []
        _nRowLabelSectionWidth_ = 0
        
        _nContentDimensionsRowLabelsLen_ = len(aContentDimensions[:RowLabels])
        for i = 1 to _nContentDimensionsRowLabelsLen_
            _item_ = aContentDimensions[:RowLabels][i]
            
            # Calculate width with growth ratio and constraints
            _nWidth_ = max([ _item_[:labelWidth], _item_[:maxContentWidth] ])
            _nWidth_ = ceil(_nWidth_ * aSettings[:RowLabelGrowthRatio])
            
            # Apply min/max constraints
            _nWidth_ = max([ _nWidth_, aSettings[:MinCellWidth] ])
            _nWidth_ = min([ _nWidth_, aSettings[:MaxHeaderWidth] ])
            
            # Update item's final width
            aContentDimensions[:RowLabels][i][:finalWidth] = _nWidth_
            _aFinalRowWidths_ + _nWidth_
            
            # Add to section width (including separators)
            _nRowLabelSectionWidth_ += _nWidth_
            if i < len(aContentDimensions[:RowLabels])
                _nRowLabelSectionWidth_ += StzLen(aDecorators[:RowLabelSeparator])
            ok
        next
        
        aCalculatedLayout[:RowLabelWidths] = _aFinalRowWidths_
        aCalculatedLayout[:RowLabelSectionWidth] = _nRowLabelSectionWidth_
        
        # 2.2 Calculate data column widths based on dimension combinations
        _aFinalDataWidths_ = []
        _aDimWidthSums_ = []  # Width sums for each primary dimension group
        
        # Get dimension values
        _aColDimValues_ = aContentDimensions[:ColumnDimValues]
        
        # Create a map for each dimension combination
        _aColDimValues16_ = _aColDimValues_[1]
        _nColDimValues16Len_ = len(_aColDimValues16_)
        for _iLoopColDimValues16_ = 1 to _nColDimValues16Len_
        	_dim1_ = _aColDimValues16_[_iLoopColDimValues16_]
            _nGroupWidth_ = 0
            
            _aColDimValues28_ = _aColDimValues_[2]
            _nColDimValues28Len_ = len(_aColDimValues28_)
            for _iLoopColDimValues28_ = 1 to _nColDimValues28Len_
            	_dim2_ = _aColDimValues28_[_iLoopColDimValues28_]
                _cKey_ = _dim1_ + "|" + _dim2_
                
                # Get measured content width or minimum width
                _nWidth_ = aSettings[:MinCellWidth]
                if @IsHashList(aContentDimensions[:DataCells][_cKey_])
                    _nWidth_ = aContentDimensions[:DataCells][_cKey_]
                ok
                
                # Apply growth ratio and constraints
                _nWidth_ = ceil(_nWidth_ * aSettings[:CellGrowthRatio])
                _nWidth_ = max([ _nWidth_, aSettings[:MinCellWidth] ])
                _nWidth_ = min([ _nWidth_, aSettings[:MaxCellWidth] ])
                
                # Add padding on both sides
                _nPaddedWidth_ = _nWidth_ + (2 * aSettings[:DefaultPadding])
                
                # Store the final width
                if !@IsHashList(_aFinalDataWidths_[_cKey_])
                    _aFinalDataWidths_[_cKey_] = _nPaddedWidth_
                else
                    _aFinalDataWidths_[_cKey_] = _nPaddedWidth_
                ok
                
                _nGroupWidth_ += _nPaddedWidth_
            next
            
            # Account for separators within the group
            if len(_aColDimValues_[2]) > 1
                _nGroupWidth_ += (len(_aColDimValues_[2]) - 1)
            ok
            
            _aDimWidthSums_ + _nGroupWidth_
        next
        
        aCalculatedLayout[:DataColumnWidths] = _aFinalDataWidths_
        
        # 2.3 Calculate total column width
        _nTotalColumnWidth_ = 0
        if bShowTotalColumn
            _nWidth_ = max([
                aContentDimensions[:TotalLabels][:width],
                aContentDimensions[:TotalCells][:width]
            ])
            
            # Apply growth and constraints
            _nWidth_ = ceil(_nWidth_ * aSettings[:CellGrowthRatio])
            _nWidth_ = max([ _nWidth_, aSettings[:MinCellWidth] ])
            _nWidth_ = min([ _nWidth_, aSettings[:MaxCellWidth] ])
            
            # Add padding
            _nTotalColumnWidth_ = _nWidth_ + (2 * aSettings[:DefaultPadding])
        ok
        
        aCalculatedLayout[:TotalColumnWidth] = _nTotalColumnWidth_
        
        # 2.4 Calculate overall table width and adjustments
        _nTableWidth_ = _nRowLabelSectionWidth_
        
        # Add width for each dimension group
        _nDimWidthSumsLen_2 = len(_aDimWidthSums_)
        for i = 1 to _nDimWidthSumsLen_2
            _nTableWidth_ += _aDimWidthSums_[i]
            if i < len(_aDimWidthSums_)
                _nTableWidth_ += 1  # Separator between dimension groups
            ok
        next
        
        # Add total column if enabled
        if bShowTotalColumn
            _nTableWidth_ += _nTotalColumnWidth_ + 1  # Include separator
        ok
        
        # Add outer border characters
        _nTableWidth_ += 2  # Left and right borders
        
        aCalculatedLayout[:TableWidth] = _nTableWidth_
        
        # Calculate left padding
        _nLeftPadding_ = aSettings[:OuterPadding]
        if aSettings[:MaxTableWidth] > 0 and _nTableWidth_ < aSettings[:MaxTableWidth]
            _nLeftPadding_ = floor((aSettings[:MaxTableWidth] - _nTableWidth_) / 2)
        ok
        
        aCalculatedLayout[:LeftPadding] = _nLeftPadding_
        
        # 2.5 Calculate border width offsets for alignment
        # This helps with complex border rendering
        _aBorderOffsets_ = []
        _nCurrentOffset_ = 0
        
        # Add row labels section offset
        _nCurrentOffset_ += _nRowLabelSectionWidth_ + 1  # +1 for the initial border character
        _aBorderOffsets_ + _nCurrentOffset_
        
        # Add each dimension group offset
        _nDimWidthSumsLen_ = len(_aDimWidthSums_)
        for i = 1 to _nDimWidthSumsLen_
            _nCurrentOffset_ += _aDimWidthSums_[i] + 1  # +1 for separator
            _aBorderOffsets_ + _nCurrentOffset_
        next
        
        aCalculatedLayout[:BorderWidthOffsets] = _aBorderOffsets_
    
    # Returns the width of the data columns under one value of the first column dimension, separators between them included.
    #
    #   nDimIndex   the position, from 1, of a value of the first column dimension, such as 2 for
    #               the second year of the pivot
    #   returns     a number: the widths of the group's columns, each with its padding, plus 1 for
    #               each separator between two of them
    #   warning     a position that is not a whole number from 1 to the number of values raises an
    #               error that names the range
    #   see         GetCellWidth, CalculateLayout
    #@ aka  Helper: Get the overall width for a specific column dimension group
    func GetDimensionGroupWidth(nDimIndex)
        _aColDimValues_ = aContentDimensions[:ColumnDimValues]
        _nGroups_ = 0
        if len(_aColDimValues_) > 0
            _nGroups_ = len(_aColDimValues_[1])
        ok
        if NOT isNumber(nDimIndex) or nDimIndex < 1 or nDimIndex > _nGroups_ or nDimIndex != floor(nDimIndex)
            stzRaise("TableDisplayConfig.GetDimensionGroupWidth: the group must be a whole number from 1 to " +
                _nGroups_ + ", the number of values of the first column dimension.")
        ok

        _nGroupWidth_ = 0
        _dim1_ = _aColDimValues_[1][nDimIndex]
        _aColDimValues27_ = _aColDimValues_[2]
        _nColDimValues27Len_ = len(_aColDimValues27_)
        for _iLoopColDimValues27_ = 1 to _nColDimValues27Len_
            _dim2_ = _aColDimValues27_[_iLoopColDimValues27_]
            _cKey_ = _dim1_ + "|" + _dim2_
            _nGroupWidth_ += aCalculatedLayout[:DataColumnWidths][_cKey_]
        next
        if _nColDimValues27Len_ > 1
            _nGroupWidth_ += (_nColDimValues27Len_ - 1)
        ok

        return _nGroupWidth_

    # Returns the MinCellWidth setting, whatever the pair of values, instead of the width computed for that data column.
    #
    #   _dim1_     the value of the first column dimension, such as 2024
    #   _dim2_     the value of the second, such as Q1
    #   returns    a number: the MinCellWidth setting
    #   warning    the lookup asks whether a width, which is a number, is a hashlist, which is
    #              always false, so the fallback is always taken; with MinCellWidth 5 it answers 5
    #              while the layout holds 8
    #   see        GetLayoutValue, CalculateLayout
    #@ aka  Helper: Get actual cell width for a specific dimension combination
    func GetCellWidth(_dim1_, _dim2_)
        _cKey_ = _dim1_ + "|" + _dim2_
        if @IsHashList(aCalculatedLayout[:DataColumnWidths][_cKey_])
            return aCalculatedLayout[:DataColumnWidths][_cKey_]
        ok
        
        return aSettings[:MinCellWidth]  # Default fallback
    
    # Sets one display setting, then recomputes the layout.
    #
    #   cSetting   the name of the setting, such as MinCellWidth or DefaultPadding
    #   _value_    the new value
    #   returns    the config itself, so calls chain
    #   warning    the settings are in aSettings: MinCellWidth, MaxCellWidth, MaxHeaderWidth,
    #              DefaultPadding, CellGrowthRatio, RowLabelGrowthRatio, MaxTableWidth and others
    #   see        Recalculate, GetLayoutValue
    #@ aka  Apply a custom setting
    func SetSetting(cSetting, _value_)
        aSettings[cSetting] = _value_
        # Recalculate on setting change
        CalculateLayout()
        return self
    
    # Returns one entry of the computed layout, but only when that entry is itself a hashlist.
    #
    #   _cKey_     the layout key, such as DataColumnWidths or TableWidth
    #   returns    the hashlist of data column widths for DataColumnWidths; an empty text for every
    #              other key, numbers and lists included
    #   warning    TableWidth, TotalColumnWidth, LeftPadding and RowLabelWidths all answer an empty
    #              text; read aCalculatedLayout directly for them
    #   see        CalculateLayout, SetSetting
    #@ aka  Get a specific layout measurement
    func GetLayoutValue(_cKey_)
        if @IsHashList(aCalculatedLayout[_cKey_])
            return aCalculatedLayout[_cKey_]
        ok
        return ""
    
    # Measures the content again and recomputes the layout, after the data or a setting changed.
    #
    #   returns    the config itself, so calls chain
    #   see        MeasureContentDimensions, CalculateLayout
    #@ aka  Update all calculations based on current data
    func Recalculate()
        MeasureContentDimensions()
        CalculateLayout()
        return self
    
    # Prints the computed dimensions: row label widths, data column widths, total column, table width and left padding.
    #
    #   returns    nothing; it prints
    #   warning    the Data Column Widths part prints no line today, for the same hashlist test as
    #              GetCellWidth
    #   see        CalculateLayout, GetLayoutValue
    #@ aka  Debug function to show all calculated dimensions
    func DebugLayout()
        see "=== TABLE LAYOUT DEBUG ===" + char(10)
        see "Row Label Section Width: " + aCalculatedLayout[:RowLabelSectionWidth] + char(10)
        see "Row Label Widths: " + char(10)
        _nCalculatedLayoutRowLabelWidthsLen_ = len(aCalculatedLayout[:RowLabelWidths])
        for i = 1 to _nCalculatedLayoutRowLabelWidthsLen_
            see "  " + aRowLabels[i] + ": " + aCalculatedLayout[:RowLabelWidths][i] + char(10)
        next
        
        see "Data Column Widths: " + char(10)
        _aColDimValues_ = aContentDimensions[:ColumnDimValues]
        _aColDimValues14_ = _aColDimValues_[1]
        _nColDimValues14Len_ = len(_aColDimValues14_)
        for _iLoopColDimValues14_ = 1 to _nColDimValues14Len_
        	_dim1_ = _aColDimValues14_[_iLoopColDimValues14_]
            _aColDimValues26_ = _aColDimValues_[2]
            _nColDimValues26Len_ = len(_aColDimValues26_)
            for _iLoopColDimValues26_ = 1 to _nColDimValues26Len_
            	_dim2_ = _aColDimValues26_[_iLoopColDimValues26_]
                _cKey_ = _dim1_ + "|" + _dim2_
                if @IsHashList(aCalculatedLayout[:DataColumnWidths][_cKey_])
                    see "  " + _cKey_ + ": " + aCalculatedLayout[:DataColumnWidths][_cKey_] + char(10)
                ok
            next
        next
        
        see "Total Column Width: " + aCalculatedLayout[:TotalColumnWidth] + char(10)
        see "Total Table Width: " + aCalculatedLayout[:TableWidth] + char(10)
        see "Left Padding: " + aCalculatedLayout[:LeftPadding] + char(10)
        see "=========================" + char(10)
    
end  # End of TableDisplayConfig class

# 2. RENDERING ENGINE
# ==================

# Prints a pivot table as text from a TableDisplayConfig: borders, two header lines, the data rows and the total row.
#
# It reads the widths already computed by the config and prints with the question-mark statement,
# one line at a time, using box-drawing characters that a theme can swap for plain ones. It keeps a
# copy of the config it is given, so build it after the settings are final. Today the printed table
# does not line up: the header block is narrower than the data rows and the total row falls below
# the bottom border (see the warning on RenderTable).
#
#   receiver   o1 = new TableRenderer(new TableDisplayConfig([ [ "Dept", "2024|Q1", "2024|Q2",
#              "Total" ], [ "Sales", 100, 200, 300 ], [ "Support", 50, 60, 110 ], [ "Total", 150,
#              260, 410 ] ], [ "Dept" ], [ "Year", "Quarter" ], "Total"))
#   example    ? classname(o1)
#              #--> tablerenderer
#   see        TableDisplayConfig, TableThemeManager
Class TableRenderer
    
    # Configuration object reference
    oConfig = ""
    
    # Builds a renderer over a table layout, to print the pivot table as text.
    #
    #   oTableConfig   the TableDisplayConfig that holds the data, the settings and the computed
    #                  widths
    #   returns        nothing; the object is built
    #   warning        the renderer keeps a COPY of the config: a setting changed on your own config
    #                  afterwards does not reach it, so build the renderer after the settings are
    #                  final
    #   see            RenderTable, TableDisplayConfig
    #@ aka  Initialize with configuration object
    func init(oTableConfig)
        oConfig = oTableConfig
        return self
    
    # Prints the whole table: the headers, the data rows and the footer.
    #
    #   returns    nothing; it prints
    #   warning    the printed table does not line up today: the top border and the two header lines
    #              are as wide as the column groups alone, narrower than the data rows, the
    #              separators of the headers do not sit above those of the rows, and the grand-total
    #              row is printed under the bottom border; the same on two different pivots
    #   see        RenderTableHeaders, RenderDataRows, RenderTableFooter
    #@ aka  Render the complete table
    func RenderTable()
        RenderTableHeaders()
        RenderDataRows()
        RenderTableFooter()
        return self
    
    # Prints the top border, the two header lines (first and second column dimension), and the separator above the data rows.
    #
    #   returns    nothing; it prints
    #   warning    the widths used for each data column come from a lookup that always falls back to
    #              MinCellWidth, so these lines are narrower than the data rows under them
    #   see        RenderTable, RenderDataRows
    #@ aka  1. Render table headers
    func RenderTableHeaders()
        # Extract needed values from config
        _aColDimValues_ = oConfig.aContentDimensions[:ColumnDimValues]
        _aRowWidths_ = oConfig.aCalculatedLayout[:RowLabelWidths]
        _aDataColumnWidths_ = oConfig.aCalculatedLayout[:DataColumnWidths]
        _nTotalColWidth_ = oConfig.aCalculatedLayout[:TotalColumnWidth]
        _nLeftPadding_ = oConfig.aCalculatedLayout[:LeftPadding]
        _nRowLabelSectionWidth_ = oConfig.aCalculatedLayout[:RowLabelSectionWidth]
        _aBorderChars_ = oConfig.aDecorators[:BorderChars]
        
        # Add top padding
        see char(10) + copy(char(10), oConfig.aSettings[:HeaderTopPadding] - 1)
        
        # 1.1 Top border
        _cLeftPad_ = copy(" ", _nLeftPadding_)
        _cTopBorder_ = _cLeftPad_ + _aBorderChars_[:TopLeft]
        
        # Add horizontal lines for each column group
        _nColDimValues1Len_8 = len(_aColDimValues_[1])
        for i = 1 to _nColDimValues1Len_8
            # Calculate width for this dimension group
            _nGroupWidth_ = 0
            _aColDimValues25_ = _aColDimValues_[2]
            _nColDimValues25Len_ = len(_aColDimValues25_)
            for _iLoopColDimValues25_ = 1 to _nColDimValues25Len_
            	_dim2_ = _aColDimValues25_[_iLoopColDimValues25_]
                _cKey_ = _aColDimValues_[1][i] + "|" + _dim2_
                if @IsHashList(_aDataColumnWidths_[_cKey_])
                    _nGroupWidth_ += _aDataColumnWidths_[_cKey_]
                else
                    _nGroupWidth_ += oConfig.aSettings[:MinCellWidth]
                ok
            next
            
            # Add separator spaces
            if len(_aColDimValues_[2]) > 1
                _nGroupWidth_ += len(_aColDimValues_[2]) - 1
            ok
            
            _cTopBorder_ += copy(_aBorderChars_[:Horizontal], _nGroupWidth_)
            
            if i < len(_aColDimValues_[1])
                _cTopBorder_ += _aBorderChars_[:TeeDown]
            ok
        next
        
        _cTopBorder_ += _aBorderChars_[:TopRight]
        ? _cTopBorder_
        
        # 1.2 First header row - first dimension
        _cHeader1_ = _cLeftPad_ + _aBorderChars_[:Vertical]
        
        _nColDimValues1Len_7 = len(_aColDimValues_[1])
        for i = 1 to _nColDimValues1Len_7
            _dim1_ = _aColDimValues_[1][i]
            
            # Calculate width for this dimension group
            _nGroupWidth_ = 0
            _aColDimValues24_ = _aColDimValues_[2]
            _nColDimValues24Len_ = len(_aColDimValues24_)
            for _iLoopColDimValues24_ = 1 to _nColDimValues24Len_
            	_dim2_ = _aColDimValues24_[_iLoopColDimValues24_]
                _cKey_ = _dim1_ + "|" + _dim2_
                if @IsHashList(_aDataColumnWidths_[_cKey_])
                    _nGroupWidth_ += _aDataColumnWidths_[_cKey_]
                else
                    _nGroupWidth_ += oConfig.aSettings[:MinCellWidth]
                ok
            next
            
            # Add separator spaces
            if len(_aColDimValues_[2]) > 1
                _nGroupWidth_ += len(_aColDimValues_[2]) - 1
            ok
            
            _cCell_ = _center(_dim1_, _nGroupWidth_)
            _cHeader1_ += _cCell_ + _aBorderChars_[:Vertical]
        next
        
        ? _cHeader1_
        
        # 1.3 Separator after first header
        _cSep1_ = _cLeftPad_ + _aBorderChars_[:Vertical]
        
        _nColDimValues1Len_6 = len(_aColDimValues_[1])
        for i = 1 to _nColDimValues1Len_6
            _dim1_ = _aColDimValues_[1][i]
            _cSep_ = ""
            
            # Add horizontal lines for each subcolumn
            _nColDimValues2Len_6 = len(_aColDimValues_[2])
            for j = 1 to _nColDimValues2Len_6
                _dim2_ = _aColDimValues_[2][j]
                _cKey_ = _dim1_ + "|" + _dim2_
                
                _nWidth_ = oConfig.aSettings[:MinCellWidth]
                if @IsHashList(_aDataColumnWidths_[_cKey_])
                    _nWidth_ = _aDataColumnWidths_[_cKey_]
                ok
                
                _cSep_ += copy(_aBorderChars_[:Horizontal], _nWidth_)
                
                if j < len(_aColDimValues_[2])
                    _cSep_ += _aBorderChars_[:TeeDown]
                ok
            next
            
            _cSep1_ += _cSep_
            
            if i < len(_aColDimValues_[1])
                _cSep1_ += _aBorderChars_[:Cross]
            ok
        next
        
        _cSep1_ += _aBorderChars_[:Vertical]
        ? _cSep1_
        
        # 1.4 Second header row with row labels and second dimension
        _nHeaderPadding_ = oConfig.aSettings[:DefaultPadding]
        _cHeader2_ = copy(" ", _nLeftPadding_ - _nRowLabelSectionWidth_)
        
        # Add row labels with separators
        _nConfigaRowLabelsLen_ = len(oConfig.aRowLabels)
        for i = 1 to _nConfigaRowLabelsLen_
            _cLabel_ = _center(oConfig.aRowLabels[i], _aRowWidths_[i])
            _cHeader2_ += _cLabel_
            
            if i < len(oConfig.aRowLabels)
                _cHeader2_ += oConfig.aDecorators[:RowLabelSeparator]
            ok
        next
        
        _cHeader2_ += _aBorderChars_[:Vertical]
        
        # Add second dimension values
        _nColDimValues1Len_5 = len(_aColDimValues_[1])
        for dim1_idx = 1 to _nColDimValues1Len_5
            _dim1_ = _aColDimValues_[1][dim1_idx]
            
            _nColDimValues2Len_5 = len(_aColDimValues_[2])
            for dim2_idx = 1 to _nColDimValues2Len_5
                _dim2_ = _aColDimValues_[2][dim2_idx]
                _cKey_ = _dim1_ + "|" + _dim2_
                
                _nWidth_ = oConfig.aSettings[:MinCellWidth]
                if @IsHashList(_aDataColumnWidths_[_cKey_])
                    _nWidth_ = _aDataColumnWidths_[_cKey_]
                ok
                
                _cHeader2_ += " " + _center(_dim2_, _nWidth_ - _nHeaderPadding_)
                
                if dim2_idx < len(_aColDimValues_[2])
                    _cHeader2_ += _aBorderChars_[:Vertical]
                ok
            next
            
            _cHeader2_ += " " + _aBorderChars_[:Vertical]
        next
        
        # Add AVERAGE/TOTAL header if enabled
        if oConfig.bShowTotalColumn
            _cHeader2_ += " " + _center(oConfig.cTotalLabel, _nTotalColWidth_ - _nHeaderPadding_)
            _cHeader2_ += " " + _aBorderChars_[:Vertical]
        ok
        
        ? _cHeader2_
        
        # 1.5 Main separator before data rows
        _cMainSep_ = _aBorderChars_[:TeeRight] + copy(_aBorderChars_[:Horizontal], _nRowLabelSectionWidth_) + _aBorderChars_[:Cross]
        
        _nColDimValues1Len_4 = len(_aColDimValues_[1])
        for i = 1 to _nColDimValues1Len_4
            _dim1_ = _aColDimValues_[1][i]
            _nGroupWidth_ = 0
            
            _nColDimValues2Len_4 = len(_aColDimValues_[2])
            for j = 1 to _nColDimValues2Len_4
                _dim2_ = _aColDimValues_[2][j]
                _cKey_ = _dim1_ + "|" + _dim2_
                
                _nWidth_ = oConfig.aSettings[:MinCellWidth]
                if @IsHashList(_aDataColumnWidths_[_cKey_])
                    _nWidth_ = _aDataColumnWidths_[_cKey_]
                ok
                
                _nGroupWidth_ += _nWidth_
                
                if j < len(_aColDimValues_[2])
                    _nGroupWidth_ += 1  # For separator
                ok
            next
            
            _cMainSep_ += copy(_aBorderChars_[:Horizontal], _nGroupWidth_)
            
            if i < len(_aColDimValues_[1])
                _cMainSep_ += _aBorderChars_[:Cross]
            ok
        next
        
        if oConfig.bShowTotalColumn
            _cMainSep_ += _aBorderChars_[:Cross] + copy(_aBorderChars_[:Horizontal], _nTotalColWidth_) + _aBorderChars_[:TeeLeft]
        else
            _cMainSep_ += _aBorderChars_[:TeeLeft]
        ok
        
        # Add left padding to the main separator
        _cMainSep_ = copy(" ", _nLeftPadding_ - 1) + _cMainSep_
        ? _cMainSep_
    
    # Prints one line per data row, with the first row label shown only when it changes and an empty line between two groups.
    #
    #   returns    nothing; it prints
    #   warning    it shows at most two row labels per line, and groups by the first
    #   see        RenderTable, RenderEmptyRow
    #@ aka  2. Render data rows
    func RenderDataRows()
        # Extract needed values from config
        _aColDimValues_ = oConfig.aContentDimensions[:ColumnDimValues]
        _aRowWidths_ = oConfig.aCalculatedLayout[:RowLabelWidths]
        _aDataColumnWidths_ = oConfig.aCalculatedLayout[:DataColumnWidths]
        _nTotalColWidth_ = oConfig.aCalculatedLayout[:TotalColumnWidth]
        _nLeftPadding_ = oConfig.aCalculatedLayout[:LeftPadding]
        _nRowLabelSectionWidth_ = oConfig.aCalculatedLayout[:RowLabelSectionWidth]
        _aBorderChars_ = oConfig.aDecorators[:BorderChars]
        aPivotData = oConfig.aPivotData
        
        _cCurrentDept_ = ""  # Track current department for grouping
        
        _nPivotDataLen_ = len(aPivotData)
        for r = 2 to _nPivotDataLen_ - 1  # Skip header and total row
            # Check if this is a new department
            if aPivotData[r][1] != _cCurrentDept_
                _cCurrentDept_ = aPivotData[r][1]
                
                # Insert empty row between departments (except for first dept)
                if r > 2
                    RenderEmptyRow()
                ok
                
                # Start row with department
                _cRowStart_ = copy(" ", _nLeftPadding_) + _aBorderChars_[:Vertical] + " "
                _cRowData_ = _padRight(_cCurrentDept_, _aRowWidths_[1] - oConfig.aSettings[:DefaultPadding])
            else
                # Empty department column for same department
                _cRowStart_ = copy(" ", _nLeftPadding_) + _aBorderChars_[:Vertical] + " "
                _cRowData_ = copy(" ", _aRowWidths_[1] - oConfig.aSettings[:DefaultPadding])
            ok
            
            # Add location if we have it
            if len(oConfig.aRowLabels) > 1
                _cRowData_ += " " + oConfig.aDecorators[:RowLabelSeparator] + " "
                _cRowData_ += _padRight(aPivotData[r][2], _aRowWidths_[2] - oConfig.aSettings[:DefaultPadding])
            ok
            
            # Pad to full row label section width if needed
            while StzLen(_cRowData_) < _nRowLabelSectionWidth_
                _cRowData_ += " "
            end
            
            _cRowData_ = _cRowStart_ + _cRowData_ + " " + _aBorderChars_[:Vertical]
            
            # Add data cells for each dimension combination
            _nColDimValues1Len_3 = len(_aColDimValues_[1])
            for dim1_idx = 1 to _nColDimValues1Len_3
                _dim1_ = _aColDimValues_[1][dim1_idx]
                
                _nColDimValues2Len_3 = len(_aColDimValues_[2])
                for dim2_idx = 1 to _nColDimValues2Len_3
                    _dim2_ = _aColDimValues_[2][dim2_idx]
                    _cKey_ = _dim1_ + "|" + _dim2_
                    
                    # Find column index for this combination
                    _nColIndex_ = 0
                    _nPivotData1Len_2 = len(aPivotData[1])
                    for c = len(oConfig.aRowLabels) + 1 to _nPivotData1Len_2
                        if aPivotData[1][c] = _cKey_
                            _nColIndex_ = c
                            exit
                        ok
                    next
                    
                    _nCellWidth_ = oConfig.aSettings[:MinCellWidth]
                    if @IsHashList(_aDataColumnWidths_[_cKey_])
                        _nCellWidth_ = _aDataColumnWidths_[_cKey_]
                    ok
                    
                    # Add data with proper padding
                    if _nColIndex_ > 0
                        _cValue_ = "" + aPivotData[r][_nColIndex_]
                        if StzLen(_cValue_) > 0
                            _cRowData_ += " " + _padLeft(_cValue_, _nCellWidth_ - oConfig.aSettings[:DefaultPadding])
                        else
                            _cRowData_ += " " + copy(" ", _nCellWidth_ - oConfig.aSettings[:DefaultPadding])
                        ok
                    else
                        _cRowData_ += " " + copy(" ", _nCellWidth_ - oConfig.aSettings[:DefaultPadding])
                    ok
                    
                    if dim2_idx < len(_aColDimValues_[2])
                        _cRowData_ += " " + _aBorderChars_[:Vertical]
                    ok
                next
                
                _cRowData_ += " " + _aBorderChars_[:Vertical]
            next
            
            # Add total column if enabled
            if oConfig.bShowTotalColumn
                _nTotalCol_ = len(aPivotData[r])
                _cTotal_ = "" + aPivotData[r][_nTotalCol_]
                
                _cRowData_ += " " + _padLeft(_cTotal_, _nTotalColWidth_ - oConfig.aSettings[:DefaultPadding])
                _cRowData_ += " " + _aBorderChars_[:Vertical]
            ok
            
            ? _cRowData_
        next
    
    # Prints one blank line inside the table's side borders, used between two groups of rows.
    #
    #   returns    nothing; it prints
    #   see        RenderDataRows
    #@ aka  3. Render empty row (for visual separation)
    func RenderEmptyRow()
        _nLeftPadding_ = oConfig.aCalculatedLayout[:LeftPadding]
        _nTableWidth_ = oConfig.aCalculatedLayout[:TableWidth]
        _aBorderChars_ = oConfig.aDecorators[:BorderChars]
        
        _cEmptyRow_ = copy(" ", _nLeftPadding_) + _aBorderChars_[:Vertical]
        _cEmptyRow_ += copy(" ", _nTableWidth_ - 2)  # -2 for the left and right borders
        _cEmptyRow_ += _aBorderChars_[:Vertical]
        
        ? _cEmptyRow_
    
    # Prints the bottom border, then the total row when the config shows it.
    #
    #   returns    nothing; it prints
    #   warning    the total row is printed below the bottom border, without a left border
    #   see        RenderTable, RenderDataRows
    #@ aka  4. Render table footer (total row)
    func RenderTableFooter()
        # Extract needed values from config
        _aColDimValues_ = oConfig.aContentDimensions[:ColumnDimValues]
        _aRowWidths_ = oConfig.aCalculatedLayout[:RowLabelWidths]
        _aDataColumnWidths_ = oConfig.aCalculatedLayout[:DataColumnWidths]
        _nTotalColWidth_ = oConfig.aCalculatedLayout[:TotalColumnWidth]
        _nLeftPadding_ = oConfig.aCalculatedLayout[:LeftPadding]
        _nRowLabelSectionWidth_ = oConfig.aCalculatedLayout[:RowLabelSectionWidth]
        _aBorderChars_ = oConfig.aDecorators[:BorderChars]
        aPivotData = oConfig.aPivotData
        
        # Bottom separator
        _cBottomSep_ = copy(" ", _nLeftPadding_)
        _cBottomSep_ += _aBorderChars_[:BottomLeft] + copy(_aBorderChars_[:Horizontal], _nRowLabelSectionWidth_)
        
        _nColDimValues1Len_2 = len(_aColDimValues_[1])
        for i = 1 to _nColDimValues1Len_2
            _dim1_ = _aColDimValues_[1][i]
            _nGroupWidth_ = 0
            
            _nColDimValues2Len_2 = len(_aColDimValues_[2])
            for j = 1 to _nColDimValues2Len_2
                _dim2_ = _aColDimValues_[2][j]
                _cKey_ = _dim1_ + "|" + _dim2_
                
                _nWidth_ = oConfig.aSettings[:MinCellWidth]
                if @IsHashList(_aDataColumnWidths_[_cKey_])
                    _nWidth_ = _aDataColumnWidths_[_cKey_]
                ok
                
                _nGroupWidth_ += _nWidth_
                
                if j < len(_aColDimValues_[2])
                    _nGroupWidth_ += 1  # For separator
                ok
            next
            
            _cBottomSep_ += _aBorderChars_[:TeeUp]
            _cBottomSep_ += copy(_aBorderChars_[:Horizontal], _nGroupWidth_)
        next
        
        if oConfig.bShowTotalColumn
            _cBottomSep_ += _aBorderChars_[:TeeUp]
            _cBottomSep_ += copy(_aBorderChars_[:Horizontal], _nTotalColWidth_)
        ok
        
        _cBottomSep_ += _aBorderChars_[:BottomRight]
        ? _cBottomSep_
        
        # Total row if enabled
        if oConfig.bShowTotalRow
            _nLastRow_ = len(aPivotData)
            _cTotalRow_ = copy(" ", _nLeftPadding_) + oConfig.cTotalLabel
            
            # Pad to row label section width
            while StzLen(_cTotalRow_) < _nLeftPadding_ + _nRowLabelSectionWidth_
                _cTotalRow_ += " "
            end
            
            _cTotalRow_ += " " + _aBorderChars_[:Vertical]
            
            # Add totals for each dimension combination
            _nColDimValues1Len_ = len(_aColDimValues_[1])
            for dim1_idx = 1 to _nColDimValues1Len_
                _dim1_ = _aColDimValues_[1][dim1_idx]
                
                _nColDimValues2Len_ = len(_aColDimValues_[2])
                for dim2_idx = 1 to _nColDimValues2Len_
                    _dim2_ = _aColDimValues_[2][dim2_idx]
                    _cKey_ = _dim1_ + "|" + _dim2_
                    
                    # Find column index for this combination
                    _nColIndex_ = 0
                    _nPivotData1Len_ = len(aPivotData[1])
                    for c = len(oConfig.aRowLabels) + 1 to _nPivotData1Len_
                        if aPivotData[1][c] = _cKey_
                            _nColIndex_ = c
                            exit
                        ok
                    next
                    
                    _nCellWidth_ = oConfig.aSettings[:MinCellWidth]
                    if @IsHashList(_aDataColumnWidths_[_cKey_])
                        _nCellWidth_ = _aDataColumnWidths_[_cKey_]
                    ok
                    
                    # Add total value with proper padding
                    if _nColIndex_ > 0
                        _cValue_ = "" + aPivotData[_nLastRow_][_nColIndex_]
                        if StzLen(_cValue_) > 0
                            _cTotalRow_ += " " + _padLeft(_cValue_, _nCellWidth_ - oConfig.aSettings[:DefaultPadding])
                        else
                            _cTotalRow_ += " " + copy(" ", _nCellWidth_ - oConfig.aSettings[:DefaultPadding])
                        ok
                    else
                        _cTotalRow_ += " " + copy(" ", _nCellWidth_ - oConfig.aSettings[:DefaultPadding])
                    ok
                    
                    if dim2_idx < len(_aColDimValues_[2])
                        _cTotalRow_ += " " + _aBorderChars_[:Vertical]
                    ok
                next
                
                _cTotalRow_ += " " + _aBorderChars_[:Vertical]
            next
            
            # Add grand total if enabled
            if oConfig.bShowTotalColumn

                _nTotalCol_ = len(aPivotData[_nLastRow_])
                _cTotal_ = "" + aPivotData[_nLastRow_][_nTotalCol_]
                
                _cTotalRow_ += " " + _padLeft(_cTotal_, _nTotalColWidth_ - oConfig.aSettings[:DefaultPadding])
                _cTotalRow_ += " " + _aBorderChars_[:Vertical]
            ok
            
            ? _cTotalRow_
        ok
    
    # Helper: Center text in a fixed width
    func _center(cText, _nWidth_)
        _nTextLen_ = StzLen(cText)
        if _nTextLen_ >= _nWidth_
            return StzLeft(cText, _nWidth_)
        ok
        
        _nLeftPad_ = floor((_nWidth_ - _nTextLen_) / 2)
        _nRightPad_ = _nWidth_ - _nTextLen_ - _nLeftPad_
        
        return copy(" ", _nLeftPad_) + cText + copy(" ", _nRightPad_)
    
    # Helper: Right pad text to fixed width
    func _padRight(cText, _nWidth_)
        _nTextLen_ = StzLen(cText)
        if _nTextLen_ >= _nWidth_
            return StzLeft(cText, _nWidth_)
        ok
        
        return cText + copy(" ", _nWidth_ - _nTextLen_)
    
    # Helper: Left pad text to fixed width
    func _padLeft(cText, _nWidth_)
        _nTextLen_ = StzLen(cText)
        if _nTextLen_ >= _nWidth_
            return StzLeft(cText, _nWidth_)
        ok
        
        return copy(" ", _nWidth_ - _nTextLen_) + cText
    
end  # End of TableRenderer class

# 3. ENHANCED CONFIGURATION MANAGEMENT
# ===================================

# Changes the settings of a table layout in batches, exports and imports them, and is meant to fire a callback on change.
#
# It works on a copy of the config it is given, readable as its oConfig attribute: a change made
# through the manager does not reach the config you built it from. The change callback does not fire
# today and OptimizeLayout has no lasting effect; the warnings on those methods give the causes.
#
#   receiver   o1 = new TableConfigManager(new TableDisplayConfig([ [ "Dept", "2024|Q1", "2024|Q2",
#              "Total" ], [ "Sales", 100, 200, 300 ], [ "Support", 50, 60, 110 ], [ "Total", 150,
#              260, 410 ] ], [ "Dept" ], [ "Year", "Quarter" ], "Total"))
#   example    o1.UpdateSettings([ [ :MinCellWidth, 9 ] ])
#              ? o1.oConfig.aSettings[:MinCellWidth]
#              #--> 9
#              ? len(o1.ExportConfig())
#              #--> 2
#   see        TableDisplayConfig, TableThemeManager
Class TableConfigManager
    
    # Reference to configuration object
    oConfig = ""
    
    # Callback function for events
    fOnConfigChanged = ""
    
    # Builds a manager that changes the settings of a table layout and fires a callback on change.
    #
    #   oTableConfig   the TableDisplayConfig to manage
    #   returns        nothing; the object is built
    #   warning        the manager keeps a COPY of the config: every change it makes lands on that
    #                  copy, readable as its oConfig attribute, and your own config stays as it was
    #   see            UpdateSettings, ImportConfig
    #@ aka  Initialize with configuration object
    func init(oTableConfig)
        oConfig = oTableConfig
        return self
    
    # Stores a function meant to run after each settings change.
    #
    #   fCallback   the function to call, with no argument
    #   returns     the manager itself, so calls chain
    #   warning     the callback never runs today: the check compares the type of the stored
    #               function with BLOCK, and Ring answers STRING for a function value; confirmed on
    #               UpdateSettings, ImportConfig and OptimizeLayout
    #   see         UpdateSettings, ImportConfig
    #@ aka  Set a callback to be called when config changes
    func SetChangeCallback(fCallback)
        fOnConfigChanged = fCallback
        return self
    
    # Applies several settings at once, then recomputes the layout.
    #
    #   aNewSettings   a list of [ name, value ] pairs, such as [ [ :MinCellWidth, 9 ] ]
    #   returns        the manager itself, so calls chain
    #   warning        it changes the manager's own copy of the config, not yours
    #   see            ImportConfig, SetChangeCallback
    #@ aka  Batch update settings
    func UpdateSettings(aNewSettings)
        _nNewSettings1Len_ = len(aNewSettings)
        for _iLoopNewSettings1_ = 1 to _nNewSettings1Len_
        	_aPair_ = aNewSettings[_iLoopNewSettings1_]
            _cKey_ = _aPair_[1]
            _value_ = _aPair_[2]										
            oConfig.SetSetting(_cKey_, _value_)
        next
        
        # Trigger recalculation
        oConfig.Recalculate()
        
        # Fire callback if set
        if type(fOnConfigChanged) = "BLOCK"
            call fOnConfigChanged()
        ok
        
        return self
    
    # Rebalances the computed widths towards their average and scales them down when the table is wider than MaxTableWidth.
    #
    #   returns    the manager itself, so calls chain
    #   warning    it has no lasting effect today: the last step recomputes the whole layout and
    #              overwrites the adjusted widths, so the widths after it are the ones a plain
    #              recomputation gives, with a MaxTableWidth of 20 as with the default; it works on
    #              the manager's own copy of the config
    #   see        UpdateSettings
    #@ aka  Auto-optimize table layout based on content
    func OptimizeLayout()
        # Analyze current content and adjust settings
        
        # 1. Adjust cell widths based on actual content
        if oConfig.aSettings[:AutoAdjustWidths]
            aRowLabels = oConfig.aContentDimensions[:RowLabels]
            _nRowLabelsLen_ = len(aRowLabels)
            for i = 1 to _nRowLabelsLen_
                _nOptimalWidth_ = max([ aRowLabels[i][:labelWidth], aRowLabels[i][:maxContentWidth] ])
                _nOptimalWidth_ = ceil(_nOptimalWidth_ * oConfig.aSettings[:RowLabelGrowthRatio])
                
                # Update the final width with constraints
                _nOptimalWidth_ = max([ _nOptimalWidth_, oConfig.aSettings[:MinCellWidth] ])
                _nOptimalWidth_ = min([ _nOptimalWidth_, oConfig.aSettings[:MaxHeaderWidth] ])
                
                oConfig.aContentDimensions[:RowLabels][i][:finalWidth] = _nOptimalWidth_
            next
        ok
        
        # 2. Balance column widths if enabled
        if oConfig.aSettings[:BalanceColumns]
            _aColDimValues_ = oConfig.aContentDimensions[:ColumnDimValues]
            _aDataColumnWidths_ = oConfig.aCalculatedLayout[:DataColumnWidths]
            
            # Find average column width
            _nTotalWidth_ = 0
            _nColumnCount_ = 0
            
            _aColDimValues13_ = _aColDimValues_[1]
            _nColDimValues13Len_ = len(_aColDimValues13_)
            for _iLoopColDimValues13_ = 1 to _nColDimValues13Len_
            	_dim1_ = _aColDimValues13_[_iLoopColDimValues13_]
                _aColDimValues23_ = _aColDimValues_[2]
                _nColDimValues23Len_ = len(_aColDimValues23_)
                for _iLoopColDimValues23_ = 1 to _nColDimValues23Len_
                	_dim2_ = _aColDimValues23_[_iLoopColDimValues23_]
                    _cKey_ = _dim1_ + "|" + _dim2_
                    if @IsHashList(_aDataColumnWidths_[_cKey_])
                        _nTotalWidth_ += _aDataColumnWidths_[_cKey_]
                        _nColumnCount_++
                    ok
                next
            next
            
            if _nColumnCount_ > 0
                _nAvgWidth_ = _nTotalWidth_ / _nColumnCount_
                
                # Adjust columns to be closer to average (but not exact)
                _aColDimValues12_ = _aColDimValues_[1]
                _nColDimValues12Len_ = len(_aColDimValues12_)
                for _iLoopColDimValues12_ = 1 to _nColDimValues12Len_
                	_dim1_ = _aColDimValues12_[_iLoopColDimValues12_]
                    _aColDimValues22_ = _aColDimValues_[2]
                    _nColDimValues22Len_ = len(_aColDimValues22_)
                    for _iLoopColDimValues22_ = 1 to _nColDimValues22Len_
                    	_dim2_ = _aColDimValues22_[_iLoopColDimValues22_]
                        _cKey_ = _dim1_ + "|" + _dim2_
                        if @IsHashList(_aDataColumnWidths_[_cKey_])
                            _nCurrentWidth_ = _aDataColumnWidths_[_cKey_]
                            _nDiff_ = _nCurrentWidth_ - _nAvgWidth_
                            
                            # Only adjust if difference is significant
                            if abs(_nDiff_) > _nAvgWidth_ * 0.3
                                _nNewWidth_ = _nCurrentWidth_ - (_nDiff_ * 0.5)
                                oConfig.aCalculatedLayout[:DataColumnWidths][_cKey_] = _nNewWidth_
                            ok
                        ok
                    next
                next
            ok
        ok
        
        # 3. Check if table exceeds maximum width
        _nTableWidth_ = oConfig.aCalculatedLayout[:TableWidth]
        _nMaxWidth_ = oConfig.aSettings[:MaxTableWidth]
        
        if _nMaxWidth_ > 0 and _nTableWidth_ > _nMaxWidth_
            # Scale down all widths proportionally
            _nScaleFactor_ = _nMaxWidth_ / _nTableWidth_
            
            # Apply to row labels
            _nConfigaCalculatedLayoutRowLabeLen_ = len(oConfig.aCalculatedLayout[:RowLabelWidths])
            for i = 1 to _nConfigaCalculatedLayoutRowLabeLen_
                oConfig.aCalculatedLayout[:RowLabelWidths][i] *= _nScaleFactor_
            next
            
            # Apply to data columns
            _aColDimValues_ = oConfig.aContentDimensions[:ColumnDimValues]
            _aColDimValues11_ = _aColDimValues_[1]
            _nColDimValues11Len_ = len(_aColDimValues11_)
            for _iLoopColDimValues11_ = 1 to _nColDimValues11Len_
            	_dim1_ = _aColDimValues11_[_iLoopColDimValues11_]
                _aColDimValues21_ = _aColDimValues_[2]
                _nColDimValues21Len_ = len(_aColDimValues21_)
                for _iLoopColDimValues21_ = 1 to _nColDimValues21Len_
                	_dim2_ = _aColDimValues21_[_iLoopColDimValues21_]
                    _cKey_ = _dim1_ + "|" + _dim2_
                    if @IsHashList(oConfig.aCalculatedLayout[:DataColumnWidths][_cKey_])
                        oConfig.aCalculatedLayout[:DataColumnWidths][_cKey_] *= _nScaleFactor_
                    ok
                next
            next
            
            # Apply to total column
            oConfig.aCalculatedLayout[:TotalColumnWidth] *= _nScaleFactor_
        ok
        
        # Trigger recalculation
        oConfig.Recalculate()
        
        # Fire callback if set
        if type(fOnConfigChanged) = "BLOCK"
            call fOnConfigChanged()
        ok
        
        return self
    
    # Returns the current settings and the computed layout as one list.
    #
    #   returns    a list [ Settings, Layout ] holding the aSettings and aCalculatedLayout of the
    #              managed config
    #   see        ImportConfig
    #@ aka  Save current configuration to a map
    func ExportConfig()
        _aConfig_ = []
        
        # Copy settings
        _aConfig_[:Settings] = oConfig.aSettings
        
        # Copy calculated measurements (for reference)
        _aConfig_[:Layout] = oConfig.aCalculatedLayout
        
        return _aConfig_
    
    # Applies the settings found in a list made by ExportConfig, then recomputes the layout.
    #
    #   _aConfig_   the list, with a Settings entry holding [ name, value ] pairs
    #   returns     the manager itself, so calls chain
    #   warning     it changes the manager's own copy of the config, not yours
    #   see         ExportConfig, UpdateSettings
    #@ aka  Load configuration from a map
    func ImportConfig(_aConfig_)
        if @IsHashList(_aConfig_[:Settings])
            # Apply all settings
            _aConfigSettings1_ = _aConfig_[:Settings]
            _nConfigSettings1Len_ = len(_aConfigSettings1_)
            for _iLoopConfigSettings1_ = 1 to _nConfigSettings1Len_
            	_aPair_ = _aConfigSettings1_[_iLoopConfigSettings1_]
                _cKey_ = _aPair_[1]
                _value_ = _aPair_[2]
                oConfig.SetSetting(_cKey_, _value_)
            next
        ok
        
        # Recalculate everything
        oConfig.Recalculate()
        
        # Fire callback if set
        if type(fOnConfigChanged) = "BLOCK"
            call fOnConfigChanged()
        ok
        
        return self
    
end  # End of TableConfigManager class

# 4. TABLE THEME MANAGER
# =====================

# Holds named looks for a table layout, four built in and any you create, each a set of widths, padding and border characters.
#
# The built-in themes are Default (rounded box-drawing borders), Simple and Compact (plain plus and
# dash characters), and Elegant (square box-drawing corners). ApplyTheme sets the theme's settings
# and border characters and recomputes the layout. Like the other managers it works on a copy of the
# config it is given, readable as its oConfig attribute.
#
#   receiver   o1 = new TableThemeManager(new TableDisplayConfig([ [ "Dept", "2024|Q1", "2024|Q2",
#              "Total" ], [ "Sales", 100, 200, 300 ], [ "Support", 50, 60, 110 ], [ "Total", 150,
#              260, 410 ] ], [ "Dept" ], [ "Year", "Quarter" ], "Total"))
#   example    ? @@( o1.ListThemes() )
#              #--> [ "default", "simple", "compact", "elegant" ]
#              o1.ApplyTheme(:Compact)
#              ? o1.oConfig.aSettings[:DefaultPadding]
#              #--> 0
#              ? o1.oConfig.aDecorators[:BorderChars][:TopLeft]
#              #--> +
#   see        TableDisplayConfig, TableRenderer, TableConfigManager
Class TableThemeManager
    
    # Reference to configuration object
    oConfig = ""
    
    # Predefined themes
    aThemes = [
        :Default = [
            :MinCellWidth = 5,
            :MaxCellWidth = 20,
            :MaxHeaderWidth = 30,
            :DefaultPadding = 1,
            :BorderChars = [
                :TopLeft = "╭",
                :TopRight = "╮",
                :BottomLeft = "╰", 
                :BottomRight = "╯",
                :Horizontal = "─",
                :Vertical = "│",
                :Cross = "┼",
                :TeeDown = "┬",
                :TeeUp = "┴",
                :TeeRight = "├",
                :TeeLeft = "┤"
            ]
        ],
        
        :Simple = [
            :MinCellWidth = 4,
            :MaxCellWidth = 15,
            :MaxHeaderWidth = 25,
            :DefaultPadding = 1,
            :BorderChars = [
                :TopLeft = "+",
                :TopRight = "+",
                :BottomLeft = "+", 
                :BottomRight = "+",
                :Horizontal = "-",
                :Vertical = "|",
                :Cross = "+",
                :TeeDown = "+",
                :TeeUp = "+",
                :TeeRight = "+",
                :TeeLeft = "+"
            ]
        ],
        
        :Compact = [
            :MinCellWidth = 3,
            :MaxCellWidth = 10,
            :MaxHeaderWidth = 15,
            :DefaultPadding = 0,
            :CellGrowthRatio = 1.0,
            :RowLabelGrowthRatio = 1.0,
            :BorderChars = [
                :TopLeft = "+",
                :TopRight = "+",
                :BottomLeft = "+", 
                :BottomRight = "+",
                :Horizontal = "-",
                :Vertical = "|",
                :Cross = "+",
                :TeeDown = "+",
                :TeeUp = "+",
                :TeeRight = "+",
                :TeeLeft = "+"
            ]
        ],
        
        :Elegant = [
            :MinCellWidth = 6,
            :MaxCellWidth = 25,
            :MaxHeaderWidth = 35,
            :DefaultPadding = 2,
            :CellGrowthRatio = 1.3,
            :RowLabelGrowthRatio = 1.7,
            :BorderChars = [
                :TopLeft = "┌",
                :TopRight = "┐",
                :BottomLeft = "└", 
                :BottomRight = "┘",
                :Horizontal = "─",
                :Vertical = "│",
                :Cross = "┼",
                :TeeDown = "┬",
                :TeeUp = "┴",
                :TeeRight = "├",
                :TeeLeft = "┤"
            ]
        ]
    ]
    
    # Builds a manager of named looks, set of widths and border characters, for a table layout.
    #
    #   oTableConfig   the TableDisplayConfig the themes are applied to
    #   returns        nothing; the object is built
    #   warning        the manager keeps a COPY of the config: a theme applied lands on that copy,
    #                  readable as its oConfig attribute, and your own config stays as it was
    #   see            ApplyTheme, ListThemes
    #@ aka  Initialize with configuration object
    func init(oTableConfig)
        oConfig = oTableConfig
        return self
    
    # Applies a named theme's widths, padding and border characters to the config, then recomputes the layout.
    #
    #   _cThemeName_   the theme's name, such as Default, Simple, Compact, Elegant or one made by
    #                  CreateTheme, without regard to case
    #   returns        the manager itself, so calls chain
    #   warning        an unknown name prints Theme not found and applies Default; the theme lands
    #                  on the manager's own copy of the config, not yours
    #   see            ListThemes, CreateTheme
    #@ aka  Apply a predefined theme
    func ApplyTheme(_cThemeName_)
        if !@IsHashList(aThemes[_cThemeName_])
            see "Theme '" + _cThemeName_ + "' not found. Using Default." + char(10)
            _cThemeName_ = :Default
        ok
        
        _aTheme_ = aThemes[_cThemeName_]
        
        # Apply theme settings to config
        _nTheme1Len_ = len(_aTheme_)
        for _iLoopTheme1_ = 1 to _nTheme1Len_
        	_aPair_ = _aTheme_[_iLoopTheme1_]
            _cKey_ = _aPair_[1]
            _value_ = _aPair_[2]
            if _cKey_ = :BorderChars
                # Special case for border chars
                _nValue1Len_ = len(_value_)
                for _iLoopValue1_ = 1 to _nValue1Len_
                	_aPairr_ = _value_[_iLoopValue1_]
                    _cBorderKey_ = _aPairr_[1]
                    _cChar_ = _aPairr_[2]
                    oConfig.aDecorators[:BorderChars][_cBorderKey_] = _cChar_
                next
            else
                # Regular settings
                oConfig.SetSetting(_cKey_, _value_)
            ok
        next
        
        # Recalculate layout
        oConfig.Recalculate()
        
        return self
    
    # Adds a named theme, or replaces one, from a list of settings.
    #
    #   _cThemeName_     the new theme's name
    #   aThemeSettings   a hashlist of settings, such as [ :MinCellWidth = 12 ], with an optional
    #                    BorderChars hashlist
    #   returns          the manager itself, so calls chain
    #   see              ApplyTheme, ListThemes
    #@ aka  Create a custom theme
    func CreateTheme(_cThemeName_, aThemeSettings)
        aThemes[_cThemeName_] = aThemeSettings
        return self
    
    # Returns the names of the themes available, the four built in and those created.
    #
    #   returns    a list of text in lower case, such as default, simple, compact, elegant
    #   see        ApplyTheme, CreateTheme
    #@ aka  Get a list of available themes
    func ListThemes()
        _aThemeNames_ = []
        _nThemes1Len_ = len(aThemes)
        for _iLoopThemes1_ = 1 to _nThemes1Len_
        	_aPair_ = aThemes[_iLoopThemes1_]
            _cKey_ = _aPair_[1]
            _value_ = _aPair_[2]
            _aThemeNames_ + _cKey_
        next
        return _aThemeNames_
    
end  # End of TableThemeManager class
