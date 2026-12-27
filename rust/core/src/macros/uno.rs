//! The words of LibreOffice's own objects (UNO): the structures and the constants that a macro names, such as
//! `com.sun.star.table.CellRangeAddress` and `com.sun.star.awt.FontWeight.BOLD`.

use super::run::{Args, Machine, Obj, Thing};
use super::syntax::{low, Record, Type, Var};
use super::value::{fault, fault_with, Res, Value};
use std::rc::Rc;

/// The start of all names.
pub(super) const ROOT: &str = "com.sun.star.";

/// The structures: their fields, each with a letter for its kind. i: a whole number, d: a number, t: a text, b: yes or no,
/// v: any value, another structure in brackets.
const RECORDS: [(&str, &str); 33] = [
    ("tableborderdistances", "i topdistance,b istopdistancevalid,i bottomdistance,b isbottomdistancevalid,i leftdistance,b isleftdistancevalid,i rightdistance,b isrightdistancevalid"),
    ("tablecolumnseparator", "i position,b isvisible"),
    ("propertyvalue", "t name,i handle,v value,i state"),
    ("namedvalue", "t name,v value"),
    ("stringpair", "t first,t second"),
    ("cellrangeaddress", "i sheet,i startcolumn,i startrow,i endcolumn,i endrow"),
    ("celladdress", "i sheet,i column,i row"),
    ("borderline", "i color,i innerlinewidth,i outerlinewidth,i linedistance"),
    ("borderline2", "i color,i innerlinewidth,i outerlinewidth,i linedistance,i linestyle,i linewidth"),
    (
        "tableborder",
        "[borderline] topline,b istoplinevalid,[borderline] bottomline,b isbottomlinevalid,[borderline] leftline,b isleftlinevalid,[borderline] rightline,b isrightlinevalid,[borderline] horizontalline,b ishorizontallinevalid,[borderline] verticalline,b isverticallinevalid,i distance,b isdistancevalid",
    ),
    (
        "tableborder2",
        "[borderline2] topline,b istoplinevalid,[borderline2] bottomline,b isbottomlinevalid,[borderline2] leftline,b isleftlinevalid,[borderline2] rightline,b isrightlinevalid,[borderline2] horizontalline,b ishorizontallinevalid,[borderline2] verticalline,b isverticallinevalid,i distance,b isdistancevalid",
    ),
    ("tablesortfield", "i field,b isascending,b iscasesensitive,i fieldtype,[locale] collatorlocale,t collatoralgorithm"),
    ("tablefilterfield", "i connection,i field,i operator,b isnumeric,d numericvalue,t stringvalue"),
    ("tablefilterfield2", "i connection,i field,i operator,b isnumeric,d numericvalue,t stringvalue"),
    ("sortfield", "i field,b sortascending,i fieldtype"),
    ("subtotalcolumn", "i column,i function"),
    ("cellprotection", "b islocked,b isformulahidden,b ishidden,b isprinthidden"),
    ("shadowformat", "i location,i shadowwidth,b istransparent,i color"),
    ("point", "i x,i y"),
    ("size", "i width,i height"),
    ("rectangle", "i x,i y,i width,i height"),
    ("locale", "t language,t country,t variant"),
    ("date", "i day,i month,i year"),
    ("time", "i nanoseconds,i seconds,i minutes,i hours,b isutc"),
    ("datetime", "i nanoseconds,i seconds,i minutes,i hours,i day,i month,i year,b isutc"),
    ("tabstop", "i position,i alignment,i decimalchar,i fillchar"),
    ("linespacing", "i mode,i height"),
    ("columnrowlabel", "i dummy"),
    ("dropcapformat", "i lines,i count,i distance"),
    ("gradient", "i style,i startcolor,i endcolor,i angle,i border,i xoffset,i yoffset,i startintensity,i endintensity,i stepcount"),
    ("searchoptions", "i algorithmtype,i searchflag,t searchstring,t replacestring,[locale] locale,i changedchars,i deletedchars,i insertedchars,i transliterateflags"),
    ("scriptcontext", "v dummy"),
    ("actionevent", "v source,t actioncommand"),
];

/// The constants, by the last word of their group.
const CONSTANTS: [(&str, &str); 56] = [
    ("horiorientation", "none=0 right=1 center=2 left=3 inside=4 outside=5 full=6 left_and_width=7"),
    ("vertorientation", "none=0 top=1 center=2 bottom=3 char_top=4 char_center=5 char_bottom=6 line_top=7 line_center=8 line_bottom=9"),
    ("filenamedisplayformat", "full=0 path=1 name=2 name_and_ext=3"),
    ("numberingtype", "chars_upper_letter=0 chars_lower_letter=1 roman_upper=2 roman_lower=3 arabic=4 number_none=5 char_special=6 page_descriptor=7 bitmap=8"),
    ("pagenumbertype", "prev=0 current=1 next=2"),
    ("pagestylelayout", "all=0 left=1 right=2 mirrored=3"),
    ("wraptextmode", "none=0 throught=1 parallel=2 dynamic=3 left=4 right=5"),
    ("cellflags", "value=1 datetime=2 string=4 annotation=8 formula=16 hardattr=32 styles=64 objects=128 editattr=256 formatted=512"),
    ("cellcontenttype", "empty=0 value=1 text=2 formula=3"),
    ("cellhorijustify", "standard=0 left=1 center=2 right=3 block=4 repeat=5"),
    ("cellvertjustify", "standard=0 top=1 center=2 bottom=3"),
    ("cellvertjustify2", "standard=0 top=1 center=2 bottom=3 block=4"),
    ("cellorientation", "standard=0 topbottom=1 bottomtop=2 stacked=3"),
    ("cellinsertmode", "none=0 down=1 right=2 rows=3 columns=4"),
    ("celldeletemode", "none=0 up=1 left=2 rows=3 columns=4"),
    ("generalfunction", "none=0 auto=1 sum=2 count=3 average=4 max=5 min=6 product=7 countnums=8 stdev=9 stdevp=10 var=11 varp=12"),
    ("generalfunction2", "none=0 auto=1 sum=2 count=3 average=4 max=5 min=6 product=7 countnums=8 stdev=9 stdevp=10 var=11 varp=12"),
    ("formularesult", "value=1 string=2 error=4"),
    ("filldirection", "to_bottom=0 to_right=1 to_top=2 to_left=3"),
    ("fillmode", "simple=0 linear=1 growth=2 date=3 auto=4"),
    ("filldatemode", "fill_date_day=0 fill_date_weekday=1 fill_date_month=2 fill_date_year=3"),
    ("filteroperator", "empty=0 not_empty=1 equal=2 not_equal=3 greater=4 greater_equal=5 less=6 less_equal=7 top_values=8 top_percent=9 bottom_values=10 bottom_percent=11"),
    ("filteroperator2", "empty=0 not_empty=1 equal=2 not_equal=3 greater=4 greater_equal=5 less=6 less_equal=7 top_values=8 top_percent=9 bottom_values=10 bottom_percent=11 contains=12 does_not_contain=13 begins_with=14 does_not_begin_with=15 ends_with=16 does_not_end_with=17"),
    ("filterconnection", "and=0 or=1"),
    ("conditionoperator", "none=0 equal=1 not_equal=2 greater=3 greater_equal=4 less=5 less_equal=6 between=7 not_between=8 formula=9"),
    ("validationtype", "any=0 whole=1 decimal=2 date=3 time=4 text_len=5 list=6 custom=7"),
    ("validationalertstyle", "stop=0 warning=1 info=2 macro=3"),
    ("namedrangeflag", "filter_criteria=1 print_area=2 column_header=4 row_header=8 hidden=16"),
    ("tablesortfieldtype", "automatic=0 numeric=1 alphanumeric=2"),
    ("tableorientation", "columns=0 rows=1"),
    ("borderlinestyle", "solid=0 dotted=1 dashed=2 double=3 thinthick_smallgap=4 embossed=10 engraved=11 outset=12 inset=13 none=32767"),
    ("shadowlocation", "none=0 top_left=1 top_right=2 bottom_left=3 bottom_right=4"),
    ("fontweight", "dontknow=0 thin=50 ultralight=60 light=75 semilight=90 normal=100 semibold=110 bold=150 ultrabold=175 black=200"),
    ("fontslant", "none=0 oblique=1 italic=2 dontknow=3"),
    ("fontunderline", "none=0 single=1 double=2 dotted=3 dontknow=4 dash=5 longdash=6 dashdot=7 dashdotdot=8 smallwave=9 wave=10 doublewave=11 bold=12"),
    ("fontstrikeout", "none=0 single=1 double=2 dontknow=3 bold=4 slash=5 x=6"),
    ("messageboxbuttons", "buttons_ok=1 buttons_ok_cancel=2 buttons_yes_no=3 buttons_yes_no_cancel=4 buttons_retry_cancel=5 buttons_abort_ignore_retry=6 default_button_ok=65536 default_button_cancel=131072 default_button_yes=196608 default_button_no=262144"),
    ("messageboxresults", "cancel=0 ok=1 yes=2 no=3 retry=4 ignore=5"),
    ("pushbuttontype", "standard=0 ok=1 cancel=2 help=3"),
    ("possize", "x=1 y=2 width=4 height=8 pos=3 size=12 possize=15"),
    ("scrollbarorientation", "horizontal=0 vertical=1"),
    ("textalign", "left=0 center=1 right=2"),
    ("messageboxtype", "messagebox=0 infobox=1 warningbox=2 errorbox=3 querybox=4"),
    ("numberformat", "all=0 defined=1 date=2 time=4 datetime=6 currency=8 number=16 scientific=32 fraction=64 percent=128 text=256 logical=1024 undefined=2048"),
    ("propertystate", "direct_value=0 default_value=1 ambiguous_value=2"),
    ("paragraphadjust", "left=0 right=1 block=2 center=3 stretch=4"),
    ("breaktype", "none=0 column_before=1 column_after=2 column_both=3 page_before=4 page_after=5 page_both=6"),
    ("controlcharacter", "paragraph_break=0 line_break=1 hard_hyphen=2 soft_hyphen=3 hard_space=4 append_paragraph=5"),
    ("writingmode", "lr_tb=0 rl_tb=1 tb_rl=2"),
    ("writingmode2", "lr_tb=0 rl_tb=1 tb_rl=2 tb_lr=3 page=4 context=6"),
    ("linespacingmode", "prop=0 minimum=1 leading=2 fix=3"),
    ("textcontentanchortype", "at_paragraph=0 as_character=1 at_page=2 at_frame=3 at_character=4"),
    ("frameSearchFlag", "auto=0 parent=1 self=2 children=4 create=8 siblings=16 tasks=32 all=23 global=55"),
    ("searchflags", "all_ignore_case=1 norm_word_only=16 reg_extended=2 reg_newline=4 reg_not_beginofline=8"),
    ("casemap", "none=0 uppercase=1 lowercase=2 title=3 smallcaps=4"),
    ("measureunit", "mm_100th=0 mm_10th=1 mm=2 cm=3 inch_1000th=4 inch_100th=5 inch_10th=6 inch=7 point=8 twip=9 m=10 km=11 pica=12 foot=13 mile=14 percent=15 pixel=16"),
];

/// The fields of a structure, by its last word.
pub(super) fn record(name: &str) -> Option<Record> {
    let name = name.rsplit('.').next().unwrap_or(name);
    let (name, fields) = RECORDS.iter().find(|r| r.0 == name)?;
    let field = |f: &str| {
        let (kind, name) = f.split_once(' ').unwrap_or(("v", f));
        let ty = match kind {
            "i" => Type::Long,
            "d" => Type::Double,
            "t" => Type::Text,
            "b" => Type::Bool,
            "v" => Type::Variant,
            k => Type::Named(format!("{ROOT}{}", k.trim_matches(['[', ']'])).into()),
        };
        Var { name: name.into(), ty, dims: None, new: false, constant: None, fixed: false, events: false }
    };
    Some(Record { name: (*name).into(), fields: fields.split(',').map(field).collect() })
}

/// The number of a constant: `com.sun.star.awt.FontWeight.BOLD`, in any letter case.
pub(super) fn constant(path: &str) -> Option<Value> {
    let mut l = path.rsplit('.');
    let (name, group) = (l.next()?, l.next()?);
    let (_, all) = CONSTANTS.iter().find(|c| c.0.eq_ignore_ascii_case(group))?;
    all.split(' ').find_map(|c| c.split_once('=').filter(|c| c.0 == name)).and_then(|c| c.1.parse().ok()).map(Value::Long)
}

/// A part of a name that begins with "com".
#[derive(Debug)]
pub(super) struct Path(pub Rc<str>);

impl Path {
    pub fn start() -> Value {
        Value::Object(Obj::Thing(Rc::new(Path("com".into()))))
    }
}

impl Thing for Path {
    fn type_name(&self) -> String {
        "Object".into()
    }

    fn get(&self, _m: &mut Machine, n: &str, _a: &Args) -> Res<Value> {
        if n.is_empty() {
            return fault_with(423, format!("Voffice does not know \"{}\"", self.0));
        }
        let path = format!("{}.{n}", self.0);
        if path.len() > 200 {
            return fault(423);
        }
        Ok(constant(&path).unwrap_or_else(|| Value::Object(Obj::Thing(Rc::new(Path(low(&path)))))))
    }

    fn set(&self, _m: &mut Machine, _n: &str, _a: &Args, _v: Value) -> Res<()> {
        fault(423)
    }

    fn each(&self, _m: &mut Machine) -> Res<Vec<Value>> {
        fault(423)
    }

    fn identity(&self) -> String {
        self.0.to_string()
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}
