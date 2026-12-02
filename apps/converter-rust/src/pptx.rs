//! Editable Office Open XML export. This writer has no office process or JavaScript runtime.

use flate2::{Compression, write::ZlibEncoder};
use serde_json::{Value, json};
use slidesage_cards::validation::json::{Object, Text, Value as Input};
use std::{collections::{BTreeMap, HashSet}, io::{Cursor, Write}, sync::LazyLock};
use zip::{ZipWriter, write::SimpleFileOptions};

const W: f64 = 13.333;
const H: f64 = 7.5;
const CQ: f64 = W / 100.;
const PT: f64 = CQ * 72.;
const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PRESENT: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";

pub enum Error {
	Request(String),
	Validation(slidesage_cards::validation::Error),
	Write,
}

struct Asset {
	mime: String,
	width: f64,
	height: f64,
	data: Vec<u8>,
	source: Value,
}

/// Parse assets first, then validate the document, then parse sources, matching the HTTP contract.
pub fn export(input: &Object) -> Result<Vec<u8>, Error> {
	let value = input.get("assets");
	let assets = if value.nullish() { Object(vec![]) } else {
		value.record().ok_or_else(|| Error::Request("assets must be an object".into()))?
	};
	let mut parsed = BTreeMap::new();
	let mut known = HashSet::new();
	for (id, value) in assets.0 {
		let entry = value.record().unwrap_or(Object(vec![]));
		let id_string = id.display();
		let mime = entry.get("mimeType").string().unwrap_or_else(|| Text::new(""));
		if !mime.is("image/png") && !mime.is("image/jpeg") {
			return Err(Error::Request(format!("assets.{id_string}.mimeType must be image/jpeg or image/png")));
		}
		let width = entry.get("width").number();
		let height = entry.get("height").number();
		if width.is_none_or(|v| v < 1.) || height.is_none_or(|v| v < 1.) {
			return Err(Error::Request(format!("assets.{id_string} must have a positive width and height")));
		}
		let data = entry.get("data").string().filter(|v| !v.blank())
			.ok_or_else(|| Error::Request(format!("assets.{id_string}.data must be a non-empty string")))?;
		known.insert(id);
		parsed.insert(id_string, Asset { mime: mime.display(), width: width.unwrap(), height: height.unwrap(), data: decode_base64(&data.display()), source: ordinary(entry.get("source")) });
	}
	let document = slidesage_cards::validation::document(input.get("document"), &known).map_err(Error::Validation)?;
	let sources = if input.get("sources").nullish() { vec![] } else {
		input.get("sources").array().ok_or_else(|| Error::Request("sources must be an array".into()))?
	};
	let sources = sources.iter().map(ordinary).collect::<Vec<_>>();
	write(&ordinary(&document), &parsed, &sources).map_err(|_| Error::Write)
}

fn ordinary(value: &Input) -> Value {
	if let Some(v) = value.string() { return Value::String(v.display()); }
	if let Some(v) = value.number() { return json!(v); }
	if let Some(v) = value.boolean() { return json!(v); }
	if let Some(v) = value.array() { return Value::Array(v.iter().map(ordinary).collect()); }
	if let Some(v) = value.record() { return Value::Object(v.0.iter().map(|(k, v)| (k.display(), ordinary(v))).collect()); }
	Value::Null
}

// Buffer.from(base64) accepts URL-safe characters and ignores whitespace and garbage.
fn decode_base64(input: &str) -> Vec<u8> {
	let mut output = vec![];
	let mut bits = 0u32;
	let mut count = 0;
	for byte in input.bytes() {
		let value = match byte { b'A'..=b'Z' => byte - b'A', b'a'..=b'z' => byte - b'a' + 26, b'0'..=b'9' => byte - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, b'=' => break, _ => continue };
		bits = (bits << 6) | value as u32;
		count += 6;
		if count >= 8 { count -= 8; output.push((bits >> count) as u8); }
	}
	output
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str { v[key].as_str().unwrap_or("") }
fn arr(v: &Value) -> &[Value] { v.as_array().map(Vec::as_slice).unwrap_or(&[]) }
fn esc(value: &str) -> String {
	value.chars().filter(|c| *c >= '\u{20}' || matches!(c, '\n' | '\r' | '\t'))
		.collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}
fn emu(value: f64) -> i64 { (value.max(0.) * 914400.).round() as i64 }
fn rounded(value: f64) -> f64 { (value * 10.).round() / 10. }
fn fill(color: &str) -> String { format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", esc(color)) }
fn transform(x: f64, y: f64, w: f64, h: f64) -> String {
	format!("<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>", emu(x), emu(y), emu(w.min((W-x).max(0.))), emu(h.min((H-y).max(0.))))
}
fn bare(v: &Value) -> String { v.as_str().unwrap_or("#000000").trim_start_matches('#').to_uppercase() }

#[derive(Clone)]
struct Colors {
	surface: String, heading: String, body: String, muted: String, accent: String, rule: String,
	head_font: String, body_font: String, series: Vec<String>, positive: String, caution: String,
}
impl Colors {
	fn load(theme: &str) -> Self {
		static THEMES: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("themes.json")).expect("embedded themes"));
		let t = &THEMES["themes"][theme]; let p = &t["palette"];
		Self { surface: bare(&p["surface"]), heading: bare(&p["heading"]), body: bare(&p["body"]), muted: bare(&p["muted"]), accent: bare(&p["accent"]), rule: bare(&p["rule"]), head_font: s(&t["fonts"]["heading"], "face").into(), body_font: s(&t["fonts"]["body"], "face").into(), series: arr(&t["chart"]["series"]).iter().map(bare).collect(), positive: bare(&t["chart"]["positive"]), caution: bare(&t["chart"]["caution"]) }
	}
	fn cover(&self) -> Self { Self { surface: "000000".into(), heading: "FFFFFF".into(), body: "F2F2F2".into(), muted: "D0D0D0".into(), accent: "FFFFFF".into(), rule: "FFFFFF".into(), ..self.clone() } }
}

#[derive(Clone)]
struct Run { text: String, bold: bool, italic: bool, link: Option<String> }
impl Run {
	fn text(text: impl Into<String>) -> Self { Self { text: text.into(), bold: false, italic: false, link: None } }
}
fn rich(value: &Value) -> Vec<Run> {
	arr(value).iter().map(|v| Run { text: s(v, "text").into(), bold: v["bold"].as_bool().unwrap_or(false), italic: v["italic"].as_bool().unwrap_or(false), link: None }).collect()
}
#[derive(Clone)]
struct Paragraph { runs: Vec<Run>, size: f64, font: String, color: String, bold: bool, leading: f64, bullet: bool, align: &'static str }
impl Paragraph {
	fn plain(text: impl Into<String>, size: f64, font: &str, color: &str, bold: bool) -> Self { Self { runs: vec![Run::text(text)], size, font: font.into(), color: color.into(), bold, leading: 1.3, bullet: false, align: "l" } }
	fn text(&self) -> String { self.runs.iter().map(|r| r.text.as_str()).collect() }
	fn height(&self, width: f64, scale: f64) -> f64 {
		wrapped_lines(&self.text(), self.size * PT * scale, (width - if self.bullet {2.1*CQ*scale} else {0.}).max(0.01)*72., self.bold) as f64 * self.size * CQ * scale * self.leading
	}
}

pub fn wrapped_lines(text: &str, size: f64, width: f64, bold: bool) -> usize {
	let glyph = if bold { 0.57 } else { 0.52 }; let space = size * glyph;
	let mut lines = 1usize; let mut used = 0.;
	for word in text.split_whitespace() {
		let word_width = word.encode_utf16().count() as f64 * size * glyph;
		if used > 0. && used + space + word_width > width { lines += 1; used = 0.; }
		lines += ((word_width / width).ceil() as usize).saturating_sub(1);
		used += if used > 0. { space } else { 0. };
		let rem = word_width % width; used += if rem == 0. { word_width } else { rem };
	}
	lines
}

#[derive(Clone)]
enum Block {
	Text(Vec<Paragraph>, f64),
	Stack(Vec<Block>, f64),
	Row(Vec<(Block, f64)>, f64, Option<&'static str>),
	Chart(Value), Table(Value), Progress(Value), Callout(Value),
	Feature(Box<Block>, Box<Block>, f64, bool),
	Dashboard(Vec<Vec<(Block, f64)>>),
}
impl Block {
	fn height(&self, width: f64, scale: f64) -> f64 {
		match self {
			Self::Text(ps, gap) => ps.iter().map(|p| p.height(width, scale)).sum::<f64>() + ps.len().saturating_sub(1) as f64 * gap * CQ * scale,
			Self::Stack(bs, gap) => bs.iter().map(|b| b.height(width, scale)).sum::<f64>() + bs.len().saturating_sub(1) as f64 * gap * CQ * scale,
			Self::Row(bs, gap, rule) => {
				let room = width - bs.len().saturating_sub(1) as f64 * gap * CQ;
				bs.iter().enumerate().map(|(i, (b, share))| b.height(room * share - if rule == &Some("left") && i > 0 {3.*CQ} else {0.}, scale) + if rule == &Some("top") {1.6*CQ*scale} else {0.}).fold(0., f64::max)
			}
			Self::Chart(v) => 12.*CQ*scale + if s(v,"caption").is_empty() {0.} else {body_par(s(v,"caption"), 1.1, &Colors::load("paper")).height(width,scale)+CQ*scale},
			Self::Table(v) => table_heights(v,width,scale).iter().sum(),
			Self::Progress(v) => arr(&v["items"]).iter().map(|m| wrapped_lines(s(m,"label"),1.6*PT*scale,(width-1.6*3.2*CQ*scale)*72.,false) as f64 *1.6*CQ*scale*1.3 +1.4*CQ*scale).sum::<f64>() + arr(&v["items"]).len().saturating_sub(1) as f64 *1.6*CQ*scale,
			Self::Callout(v) => { let mut p=body_par("",1.7,&Colors::load("paper")); p.runs=rich(&v["text"]); p.height(width-5.15*CQ*scale,scale)+0.6*CQ*scale },
			Self::Feature(a,b,share,row) => if *row { a.height((width-3.*CQ*scale)*share,scale).max(b.height((width-3.*CQ*scale)*(1.-share),scale)) } else { a.height(width,scale)+b.height(width,scale)+if matches!(**b,Self::Stack(ref bs,_) if bs.is_empty()) {0.} else {3.*CQ*scale} },
			Self::Dashboard(rows) => rows.iter().map(|row| { let room=width-row.len().saturating_sub(1) as f64*3.*CQ*scale; row.iter().map(|(b,share)| b.height(room*share,scale)).fold(0.,f64::max) }).sum::<f64>() + rows.len().saturating_sub(1) as f64*2.4*CQ*scale,
		}
	}
	fn draw(&self, slide: &mut Slide<'_>, x:f64,y:f64,width:f64,scale:f64,height:Option<f64>) -> Result<(), ()> {
		let c=slide.colors.clone();
		match self {
			Self::Text(ps,gap) => slide.text(ps,x,y,width,self.height(width,scale),scale,*gap),
			Self::Stack(bs,gap) => {
				let mut top=y;
				for (i,b) in bs.iter().enumerate() { let own=b.height(width,scale); let h=if i+1==bs.len() {height.map(|h| (y+h-top).max(0.))} else {Some(own)}; b.draw(slide,x,top,width,scale,h)?; top+=own+gap*CQ*scale; }
			}
			Self::Row(bs,gap,rule) => {
				let room=width-bs.len().saturating_sub(1) as f64*gap*CQ; let mut left=x; let h=self.height(width,scale);
				for (i,(b,share)) in bs.iter().enumerate() {
					let offset=if rule==&Some("left")&&i>0 {3.*CQ} else {0.}; let dy=if rule==&Some("top") {1.6*CQ*scale} else {0.};
					if *rule==Some("top") || (*rule==Some("left")&&i>0) { slide.shape("line",left,y,if *rule==Some("top") {room*share} else {0.},if *rule==Some("left"){h}else{0.},&c.rule,true); }
					b.draw(slide,left+offset,y+dy,room*share-offset,scale,None)?; left+=room*share+gap*CQ;
				}
			}
			Self::Chart(v) => {
				let caption=body_par(s(v,"caption"),1.1,&c); let ch=if s(v,"caption").is_empty(){0.}else{caption.height(width,scale)+CQ*scale}; let plot=(height.unwrap_or(self.height(width,scale))-ch).max(0.01);
				slide.chart(v,x,y,width,plot,scale)?;
				if ch>0. {slide.text(&[Paragraph {color:c.muted,..caption}],x,y+plot+CQ*scale,width,ch-CQ*scale,scale,0.);}
			}
			Self::Table(v) => slide.table(v,x,y,width,scale),
			Self::Progress(v) => {
				let mut top=y; let vw=1.6*3.2*CQ*scale;
				for meter in arr(&v["items"]) {
					let p=body_par(s(meter,"label"),1.6,&c); let lh=p.height(width-vw,scale); slide.text(&[p],x,top,width-vw,lh,scale,0.);
					let mut value=Paragraph::plain(format!("{}%",meter["value"]),1.6,&c.head_font,&c.heading,true);value.align="r";slide.text(&[value],x+width-vw,top,vw,lh,scale,0.);
					let ty=top+lh+0.6*CQ*scale; let th=0.8*CQ*scale;slide.shape("roundRect",x,ty,width,th,&c.rule,false);
					let value=meter["value"].as_f64().unwrap_or(0.);if value>0. {slide.shape("roundRect",x,ty,(width*value/100.).max(th),th,&c.series[0],false);}
					top+=lh+3.*CQ*scale;
				}
			}
			Self::Callout(v) => {
				let tone=s(v,"tone"); let color=match tone {"positive"=>&c.positive,"caution"=>&c.caution,_=>&c.accent};
				slide.shape("rect",x,y,0.35*CQ*scale,self.height(width,scale),color,false);
				let mut mark=Paragraph::plain(match tone {"positive"=>"✓","caution"=>"!",_=>"i"},1.4,&c.body_font,color,true);mark.align="ctr";
				slide.text(&[mark],x+1.95*CQ*scale,y+0.3*CQ*scale,2.*CQ*scale,2.*CQ*scale,scale,0.);
				let mut p=body_par("",1.7,&c); p.runs=rich(&v["text"]);let inset=5.15*CQ*scale;let h=p.height(width-inset,scale);slide.text(&[p],x+inset,y+0.3*CQ*scale,width-inset,h,scale,0.);
			}
			Self::Feature(a,b,share,row) => {
				let total=height.unwrap_or(self.height(width,scale));
				if *row {
					let left=(width-3.*CQ*scale)*share;let right=(width-3.*CQ*scale)*(1.-share);let own=b.height(right,scale);
					a.draw(slide,x,y,left,scale,if matches!(**a,Self::Chart(_)){Some(total)}else{None})?;
					b.draw(slide,x+left+3.*CQ*scale,y+((total-own)/2.).max(0.),right,scale,None)?;
				} else {
					let bh=b.height(width,scale); let gap=if bh>0.{3.*CQ*scale}else{0.};let ah=if matches!(**a,Self::Chart(_)){(total-bh-gap).max(0.)}else{a.height(width,scale)};
					a.draw(slide,x,y,width,scale,Some(ah))?;b.draw(slide,x,y+ah+gap,width,scale,None)?;
				}
			}
			Self::Dashboard(rows) => {
				let natural:Vec<f64>=rows.iter().map(|row| {let room=width-row.len().saturating_sub(1) as f64*3.*CQ*scale;row.iter().map(|(b,share)|b.height(room*share,scale)).fold(0.,f64::max)}).collect();
				let spare=height.unwrap_or(self.height(width,scale))-rows.len().saturating_sub(1) as f64*2.4*CQ*scale;let even=spare/rows.len().max(1) as f64;let tall:Vec<f64>=natural.iter().copied().filter(|h|*h>even).collect();let rest=(spare-tall.iter().sum::<f64>())/(rows.len()-tall.len()).max(1) as f64;
				let mut top=y;for (i,row) in rows.iter().enumerate(){let h=natural[i].max(if tall.is_empty(){even}else{rest});let room=width-row.len().saturating_sub(1) as f64*3.*CQ*scale;let mut left=x;for (b,share) in row {let cw=room*share;let grows=matches!(b,Self::Chart(_));let own=b.height(cw,scale);b.draw(slide,left,top+if grows{0.}else{((h-own)/2.).max(0.)},cw,scale,if grows{Some(h)}else{None})?;left+=cw+3.*CQ*scale;}top+=h+2.4*CQ*scale;}
			}
		}
		Ok(())
	}
}

fn body_par(text:impl Into<String>,size:f64,c:&Colors)->Paragraph {Paragraph::plain(text,size,&c.body_font,&c.body,false)}
fn text_block(node:&Value,size:f64,c:&Colors,heading:bool)->Block {
	let mut p=Paragraph::plain("",size,if heading{&c.head_font}else{&c.body_font},if heading{&c.heading}else{&c.body},heading);p.runs=rich(&node["text"]);if heading{p.leading=1.1;}Block::Text(vec![p],0.)
}
fn equal(bs:Vec<Block>,gap:f64,rule:Option<&'static str>)->Block {let share=1./bs.len().max(1) as f64;Block::Row(bs.into_iter().map(|b|(b,share)).collect(),gap,rule)}
fn widget(v:&Value)->Block {match s(v,"type"){"chart"=>Block::Chart(v.clone()),"table"=>Block::Table(v.clone()),"progress"=>Block::Progress(v.clone()),_=>Block::Callout(v.clone())}}
fn bullet_block(v:&Value,c:&Colors)->Block {Block::Text(arr(&v["items"]).iter().map(|item|{let mut p=body_par("",1.9,c);p.runs=rich(&item["text"]);p.bullet=true;p}).collect(),1.2)}
fn span(v:&Value)->f64 {match s(v,"size"){"small"=>4.,"medium"=>6.,"large"=>8.,_=>12.}}
fn body(card:&Value,c:&Colors)->Block {
	let layout=s(card,"layout");let nodes=arr(&card["nodes"]);let mut bs=vec![];
	let gap=match layout{"title"=>2.,"statement"|"quote"|"image-left"|"image-right"=>2.4,"process"|"stats"=>3.4,"cover"=>1.6,"chart"|"table"|"dashboard"=>2.6,_=>3.};
	if let Some(h)=nodes.iter().find(|n|s(n,"type")=="heading"){bs.push(text_block(h,if matches!(layout,"title"|"cover"){5.4}else{3.4},c,true));}
	match layout {
		"title"|"cover"|"statement"|"bullets"|"image-left"|"image-right"=>{
			if matches!(layout,"bullets"|"image-left"|"image-right"){for n in nodes.iter().filter(|n|s(n,"type")=="bullets"){bs.push(bullet_block(n,c));}}
			for n in nodes.iter().filter(|n|s(n,"type")=="paragraph"){bs.push(text_block(n,if matches!(layout,"title"|"cover"|"statement"){2.2}else{1.8},c,false));}
		}
		"comparison"=>for n in nodes.iter().filter(|n|s(n,"type")=="columns"){
			bs.push(equal(arr(&n["columns"]).iter().map(|col|Block::Stack(vec![Block::Text(vec![Paragraph::plain(s(col,"heading"),2.1,&c.head_font,&c.accent,true)],0.),Block::Text(arr(&col["items"]).iter().map(|item|{let mut p=body_par("",1.7,c);p.runs=rich(&item["text"]);p}).collect(),1.)],1.4)).collect(),3.,Some("left")));
		},
		"process"=>for n in nodes.iter().filter(|n|s(n,"type")=="steps"){
			bs.push(equal(arr(&n["items"]).iter().enumerate().map(|(i,item)|{let mut blocks=vec![Block::Text(vec![Paragraph::plain(format!("{:02}",i+1),1.6,&c.body_font,&c.accent,true)],0.),Block::Text(vec![Paragraph::plain(s(item,"title"),1.9,&c.head_font,&c.heading,true)],0.)];if !item["detail"].is_null(){let mut p=body_par("",1.5,c);p.runs=rich(&item["detail"]);blocks.push(Block::Text(vec![p],0.));}Block::Stack(blocks,1.)}).collect(),2.4,Some("top")));
		},
		"quote"=>for n in nodes.iter().filter(|n|s(n,"type")=="quote"){
			let mut p=Paragraph::plain("",3.2,&c.head_font,&c.heading,false);p.leading=1.2;p.runs=vec![Run::text("“")];p.runs.extend(rich(&n["text"]));p.runs.push(Run::text("”"));let mut blocks=vec![Block::Text(vec![p],0.)];if !s(n,"attribution").is_empty(){blocks.push(Block::Text(vec![Paragraph::plain(s(n,"attribution"),1.7,&c.body_font,&c.muted,false)],0.));}bs.push(Block::Stack(blocks,2.));
		},
		"stats"=>{
			bs.push(equal(nodes.iter().filter(|n|s(n,"type")=="stat").map(|n|{let mut p=Paragraph::plain(s(n,"value"),5.,&c.head_font,&c.accent,true);p.leading=1.1;Block::Stack(vec![Block::Text(vec![p],0.),Block::Text(vec![body_par(s(n,"label"),1.6,c)],0.)],0.6)}).collect(),3.,None));
			for n in nodes.iter().filter(|n|s(n,"type")=="paragraph"){bs.push(text_block(n,1.8,c,false));}
		}
		"chart"|"table"=>{
			let main=nodes.iter().find(|n|s(n,"type")==layout);
			let text=Block::Stack(nodes.iter().filter(|n|matches!(s(n,"type"),"paragraph"|"bullets"|"callout")).map(|n|match s(n,"type"){"paragraph"=>text_block(n,1.8,c,false),"bullets"=>bullet_block(n,c),_=>widget(n)}).collect(),1.8);
			if let Some(n)=main{let has_text=!matches!(text,Block::Stack(ref v,_)if v.is_empty());bs.push(Block::Feature(Box::new(widget(n)),Box::new(text),span(n)/12.,has_text&&span(n)<12.));}else{bs.push(text);}
		}
		"dashboard"=>{
			let mut rows:Vec<Vec<(Block,f64)>>=vec![];let mut used=12.;for n in nodes.iter().filter(|n|matches!(s(n,"type"),"chart"|"table"|"progress"|"callout")){let own=span(n);if used+own>12.{rows.push(vec![]);used=0.;}rows.last_mut().unwrap().push((widget(n),own));used+=own;}for row in &mut rows{let total: f64=row.iter().map(|(_,share)|share).sum();for (_,share)in row{*share/=total;}}bs.push(Block::Dashboard(rows));
		}
		_=>{}
	}
	Block::Stack(bs,gap)
}

fn table_rows(v:&Value)->Vec<Vec<String>> {std::iter::once(arr(&v["columns"]).iter().map(|x|x.as_str().unwrap_or("").to_string()).collect()).chain(arr(&v["rows"]).iter().map(|r|arr(&r["cells"]).iter().map(|x|x.as_str().unwrap_or("").to_string()).collect())).collect()}
fn table_heights(v:&Value,width:f64,scale:f64)->Vec<f64> {let cw=width/arr(&v["columns"]).len().max(1) as f64-2.*CQ*scale;table_rows(v).iter().enumerate().map(|(i,cells)|cells.iter().map(|cell|wrapped_lines(cell,1.5*PT*scale,cw.max(0.01)*72.,i==0)).max().unwrap_or(1) as f64 *1.5*CQ*scale*1.3+1.5*CQ*scale).collect()}

struct Package { files: BTreeMap<String,Vec<u8>>, types: BTreeMap<String,String>, charts:usize, media:usize }
impl Package {
	fn new()->Self{Self{files:BTreeMap::new(),types:BTreeMap::new(),charts:0,media:0}}
	fn part(&mut self,name:impl Into<String>,data:impl Into<Vec<u8>>,kind:&str){let name=name.into();if !kind.is_empty(){self.types.insert(name.clone(),kind.into());}self.files.insert(name,data.into());}
	fn finish(mut self)->Result<Vec<u8>,()>{
		let overrides=self.types.iter().map(|(name,kind)|format!("<Override PartName=\"/{}\" ContentType=\"{}\"/>",esc(name),esc(kind))).collect::<String>();
		self.part("[Content_Types].xml",format!("{XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>{overrides}</Types>"),"");
		zip_files(self.files)
	}
}
fn zip_files(files:BTreeMap<String,Vec<u8>>)->Result<Vec<u8>,()>{let mut zip=ZipWriter::new(Cursor::new(vec![]));for(name,data)in files{zip.start_file(name,SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).map_err(|_|())?;zip.write_all(&data).map_err(|_|())?;}Ok(zip.finish().map_err(|_|())?.into_inner())}
fn relationship(id:usize,kind:&str,target:&str,external:bool)->String{format!("<Relationship Id=\"rId{id}\" Type=\"{OFFICE}/{kind}\" Target=\"{}\"{}/>",esc(target),if external{" TargetMode=\"External\""}else{""})}
fn relationships(parts:&[String])->String{format!("{XML}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",parts.join(""))}
fn tree()->&'static str{"<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>"}
fn namespace()->String{format!("xmlns:a=\"{DRAW}\" xmlns:r=\"{OFFICE}\" xmlns:p=\"{PRESENT}\"")}

struct Slide<'a>{package:&'a mut Package, colors:Colors,xml:String,rels:Vec<String>,next_id:usize}
impl Slide<'_>{
	fn id(&mut self)->usize{self.next_id+=1;self.next_id}
	fn rel(&mut self,kind:&str,target:&str,external:bool)->usize{let id=self.rels.len()+1;self.rels.push(relationship(id,kind,target,external));id}
	fn paragraph(&mut self,p:&Paragraph,scale:f64,before:f64)->String{
		let size=(rounded(p.size*PT*scale)*100.).round() as i64;let bullet=if p.bullet{format!("<a:buChar char=\"●\"/>")}else{"<a:buNone/>".into()};
		let indent=if p.bullet{format!(" marL=\"{}\" indent=\"-{}\"",emu(2.1*CQ*scale),emu(0.7*CQ*scale))}else{String::new()};
		let mut xml=format!("<a:p><a:pPr algn=\"{}\"{}><a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>{bullet}</a:pPr>",p.align,indent,(rounded(p.size*PT*scale*p.leading)*100.).round()as i64,(rounded(before*PT*scale)*100.).round()as i64);
		let empty=vec![Run::text("")];let runs=if p.runs.is_empty(){&empty}else{&p.runs};
		for run in runs{
			let link=run.link.as_ref().map(|url|{let id=self.rel("hyperlink",url,true);format!("<a:hlinkClick r:id=\"rId{id}\"/>")}).unwrap_or_default();
			xml+=&format!("<a:r><a:rPr lang=\"en-US\" sz=\"{size}\" b=\"{}\" i=\"{}\">{}<a:latin typeface=\"{}\"/><a:ea typeface=\"{}\"/><a:cs typeface=\"{}\"/>{link}</a:rPr><a:t>{}</a:t></a:r>",u8::from(p.bold||run.bold),u8::from(run.italic),fill(&p.color),esc(&p.font),esc(&p.font),esc(&p.font),esc(&run.text));
		}
		xml+=&format!("<a:endParaRPr lang=\"en-US\" sz=\"{size}\"/></a:p>");xml
	}
	fn text(&mut self,paragraphs:&[Paragraph],x:f64,y:f64,w:f64,h:f64,scale:f64,gap:f64){
		let id=self.id();let text=paragraphs.iter().enumerate().map(|(i,p)|self.paragraph(p,scale,if i>0{gap}else{0.})).collect::<String>();
		self.xml+=&format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Text {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr><p:txBody><a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\"><a:normAutofit/></a:bodyPr><a:lstStyle/>{text}</p:txBody></p:sp>",transform(x,y,w,h));
	}
	fn shape(&mut self,kind:&str,x:f64,y:f64,w:f64,h:f64,color:&str,line:bool){let id=self.id();let style=if line{format!("<a:noFill/><a:ln w=\"9525\">{}</a:ln>",fill(color))}else{format!("{}<a:ln><a:noFill/></a:ln>",fill(color))};self.xml+=&format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"{kind}\"><a:avLst/></a:prstGeom>{style}</p:spPr></p:sp>",transform(x,y,w,h));}
	fn image(&mut self,node:&Value,asset:&Asset,x:f64,y:f64,w:f64,h:f64)->Result<(),()>{
		if !asset.width.is_finite()||!asset.height.is_finite(){return Err(());}
		self.package.media+=1;let n=self.package.media;let extension=if asset.mime=="image/png"{"png"}else{"jpeg"};let name=format!("image{n}.{extension}");self.package.part(format!("ppt/media/{name}"),asset.data.clone(),&asset.mime);let rel=self.rel("image",&format!("../media/{name}"),false);let id=self.id();
		let fx=node["focus"]["x"].as_f64().unwrap_or(0.5);let fy=node["focus"]["y"].as_f64().unwrap_or(0.5);let ratio=asset.width/asset.height;
		let (x,y,w,h,crop)=if s(node,"fit")=="contain"{let iw=w.min(h*ratio);let ih=iw/ratio;(x+(w-iw)*fx,y+(h-ih)*fy,iw,ih,String::new())}else{
			let iw=w.max(h*ratio);let ih=iw/ratio;let left=((iw-w)*fx/iw*100000.).round() as i64;let right=((iw-w)*(1.-fx)/iw*100000.).round()as i64;let top=((ih-h)*fy/ih*100000.).round()as i64;let bottom=((ih-h)*(1.-fy)/ih*100000.).round()as i64;(x,y,w,h,format!("<a:srcRect l=\"{left}\" t=\"{top}\" r=\"{right}\" b=\"{bottom}\"/>"))
		};
		self.xml+=&format!("<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\" descr=\"{}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId{rel}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",esc(s(node,"alt")),transform(x,y,w,h));Ok(())
	}
	fn table(&mut self,v:&Value,x:f64,y:f64,w:f64,scale:f64){
		let c=self.colors.clone();let rows=table_rows(v);let columns=arr(&v["columns"]).len();let heights=table_heights(v,w,scale);let h=heights.iter().sum::<f64>();let id=self.id();
		let grid=(0..columns).map(|_|format!("<a:gridCol w=\"{}\"/>",emu(w/columns as f64))).collect::<String>();let mut xml=String::new();
		let numeric:Vec<bool>=(0..columns).map(|col|{let cells:Vec<&str>=rows.iter().skip(1).filter_map(|r|r.get(col)).map(String::as_str).filter(|v|!v.is_empty()).collect();!cells.is_empty()&&cells.iter().all(|v|numeric_cell(v))}).collect();
		for(i,row)in rows.iter().enumerate(){xml+=&format!("<a:tr h=\"{}\">",emu(heights[i]));for(col,cell)in row.iter().enumerate(){let mut p=Paragraph::plain(cell,1.5,if i==0{&c.head_font}else{&c.body_font},if i==0{&c.heading}else{&c.body},i==0);p.align=if numeric[col]{"r"}else{"l"};let paragraph=self.paragraph(&p,scale,0.);xml+=&format!("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{paragraph}</a:txBody><a:tcPr marL=\"{}\" marR=\"{}\" marT=\"{}\" marB=\"{}\" anchor=\"t\"><a:lnL><a:noFill/></a:lnL><a:lnR><a:noFill/></a:lnR><a:lnT><a:noFill/></a:lnT><a:lnB w=\"{}\">{}</a:lnB><a:noFill/></a:tcPr></a:tc>",emu(CQ*scale),emu(CQ*scale),emu(0.75*CQ*scale),emu(0.75*CQ*scale),if i==0{19050}else{9525},fill(&c.rule));}xml+="</a:tr>";}
		self.xml+=&format!("<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"{DRAW}/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"0\"/><a:tblGrid>{grid}</a:tblGrid>{xml}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",frame_transform(x,y,w,h));
	}
	fn chart(&mut self,v:&Value,x:f64,y:f64,w:f64,h:f64,scale:f64)->Result<(),()>{
		self.package.charts+=1;let n=self.package.charts;let xml=chart_xml(v,&self.colors,scale);self.package.part(format!("ppt/charts/chart{n}.xml"),xml,"application/vnd.openxmlformats-officedocument.drawingml.chart+xml");
		self.package.part(format!("ppt/embeddings/Microsoft_Excel_Sheet{n}.xlsx"),workbook(v)?,"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
		self.package.part(format!("ppt/charts/_rels/chart{n}.xml.rels"),relationships(&[relationship(1,"package",&format!("../embeddings/Microsoft_Excel_Sheet{n}.xlsx"),false)]),"");
		let rel=self.rel("chart",&format!("../charts/chart{n}.xml"),false);let id=self.id();
		self.xml+=&format!("<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Chart {id}\" descr=\"{} chart of {}\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"{DRAW}/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId{rel}\"/></a:graphicData></a:graphic></p:graphicFrame>",esc(s(v,"kind")),esc(&arr(&v["series"]).iter().map(|v|s(v,"name")).collect::<Vec<_>>().join(", ")),frame_transform(x,y,w,h));Ok(())
	}
}
fn frame_transform(x:f64,y:f64,w:f64,h:f64)->String{transform(x,y,w,h).replace("a:xfrm","p:xfrm")}
fn numeric_cell(v:&str)->bool{
	let mut text=v.trim();if let Some(rest)=text.strip_prefix(['-','+','−']){text=rest;}if let Some(rest)=text.strip_prefix(['$','€','£','¥','₹']){text=rest;}let text=text.trim_start();let numeric=text.chars().take_while(|c|c.is_ascii_digit()||matches!(c,'.'|',')).count();if numeric==0{return false;}let end=text[numeric..].trim_start();end.is_empty()||end=="%"||(end.len()<=3&&end.chars().all(|c|c.is_ascii_alphabetic()))
}
fn chart_format(v:&Value)->String{let whole=arr(&v["series"]).iter().all(|s|arr(&s["values"]).iter().all(|v|v.as_f64().is_some_and(|n|n.fract()==0.)));let quote=|text:&str|if text.is_empty(){String::new()}else{format!("\"{}\"",text.replace('"',""))};format!("{}#,##0{}{}",quote(s(v,"prefix")),if whole{""}else{".0#"},quote(s(v,"suffix")))}
fn chart_text(c:&Colors,color:&str,size:f64)->String{format!("<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{}\">{}<a:latin typeface=\"{}\"/></a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>",(rounded(size)*100.).round()as i64,fill(color),esc(&c.body_font))}
fn chart_xml(v:&Value,c:&Colors,scale:f64)->String{
	let kind=s(v,"kind");let pie=matches!(kind,"pie"|"donut");let series=arr(&v["series"]);let cats=arr(&v["categories"]);let format=esc(&chart_format(v));let single=series.len()==1;
	let mut data=String::new();
	for(i,ser)in series.iter().enumerate(){
		let col=(b'B'+i as u8)as char;let color=&c.series[i%c.series.len()];let shape=if kind=="line"{format!("<c:spPr><a:ln w=\"28575\">{}</a:ln></c:spPr>",fill(color))}else{format!("<c:spPr>{}<a:ln><a:noFill/></a:ln></c:spPr>",fill(color))};
		data+=&format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f><c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>{shape}",esc(s(ser,"name")));
		if pie{for(j,_)in cats.iter().enumerate(){data+=&format!("<c:dPt><c:idx val=\"{j}\"/><c:spPr>{}<a:ln w=\"19050\">{}</a:ln></c:spPr></c:dPt>",fill(&c.series[j%c.series.len()]),fill(&c.surface));}}
		if kind=="line"{data+=&format!("<c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/><c:spPr>{}<a:ln><a:noFill/></a:ln></c:spPr></c:marker>",fill(color));}
		let labels=cats.iter().enumerate().map(|(j,v)|format!("<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>",esc(v.as_str().unwrap_or("")))).collect::<String>();
		let values=arr(&ser["values"]).iter().enumerate().map(|(j,v)|format!("<c:pt idx=\"{j}\"><c:v>{v}</c:v></c:pt>")).collect::<String>();let end=cats.len()+1;
		data+=&format!("<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${end}</c:f><c:strCache><c:ptCount val=\"{}\"/>{labels}</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${end}</c:f><c:numCache><c:formatCode>{format}</c:formatCode><c:ptCount val=\"{}\"/>{values}</c:numCache></c:numRef></c:val>",cats.len(),cats.len());if kind=="line"{data+="<c:smooth val=\"0\"/>";}data+="</c:ser>";
	}
	let labelled=single&&cats.len()<=8&&matches!(kind,"bar"|"column");
	let labels=format!("<c:dLbls><c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>{}<c:dLblPos val=\"{}\"/><c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"{}\"/><c:showBubbleSize val=\"0\"/></c:dLbls>",if pie{"0%"}else{&format},chart_text(c,&c.heading,1.25*PT*scale),if pie{"bestFit"}else if kind=="line"{"t"}else{"outEnd"},u8::from(labelled),u8::from(pie));
	let tag=match kind{"column"|"bar"|"stacked-column"=>"barChart","line"=>"lineChart","area"=>"areaChart","donut"=>"doughnutChart",_=>"pieChart"};
	let config=match kind{"column"|"bar"|"stacked-column"=>format!("<c:barDir val=\"{}\"/><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>",if kind=="bar"{"bar"}else{"col"},if kind=="stacked-column"{"stacked"}else{"clustered"}),"line"|"area"=>"<c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>".into(),_=>"<c:varyColors val=\"1\"/>".into()};
	let end=if pie{format!("<c:firstSliceAng val=\"0\"/>{}",if kind=="donut"{"<c:holeSize val=\"62\"/>"}else{""})}else{format!("{}<c:axId val=\"100001\"/><c:axId val=\"100002\"/>",if tag=="barChart"{if kind=="stacked-column"{"<c:gapWidth val=\"40\"/><c:overlap val=\"100\"/>"}else{"<c:gapWidth val=\"40\"/>"}}else{""})};
	let mut axes=String::new();if !pie{
		let tx=chart_text(c,&c.muted,1.25*PT*scale);let horizontal=kind=="bar";
		axes=format!("<c:catAx><c:axId val=\"100001\"/><c:scaling><c:orientation val=\"{}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:spPr><a:ln>{}</a:ln></c:spPr>{tx}<c:crossAx val=\"100002\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/></c:catAx><c:valAx><c:axId val=\"100002\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"{}\"/><c:axPos val=\"{}\"/><c:majorGridlines><c:spPr><a:ln w=\"9525\">{}</a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode=\"{format}\" sourceLinked=\"0\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:spPr><a:ln><a:noFill/></a:ln></c:spPr>{tx}<c:crossAx val=\"100001\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>",if horizontal{"maxMin"}else{"minMax"},if horizontal{"l"}else{"b"},fill(&c.muted),u8::from(horizontal&&labelled),if horizontal{"b"}else{"l"},fill(&c.rule));
	}
	let legend=if pie||!single{format!("<c:legend><c:legendPos val=\"{}\"/><c:layout/><c:overlay val=\"0\"/>{}</c:legend>",if pie{"r"}else{"t"},chart_text(c,&c.body,if pie{1.4*PT*scale}else{1.3*PT*scale}))}else{String::new()};
	format!("{XML}<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"{DRAW}\" xmlns:r=\"{OFFICE}\"><c:date1904 val=\"0\"/><c:lang val=\"en-US\"/><c:roundedCorners val=\"0\"/><c:chart><c:autoTitleDeleted val=\"1\"/><c:plotArea><c:layout/><c:{tag}>{config}{data}{labels}{end}</c:{tag}>{axes}<c:spPr>{}<a:ln><a:noFill/></a:ln></c:spPr></c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/><c:showDLblsOverMax val=\"0\"/></c:chart><c:spPr>{}<a:ln><a:noFill/></a:ln></c:spPr><c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>",fill(&c.surface),fill(&c.surface))
}
fn workbook(v:&Value)->Result<Vec<u8>,()>{
	let mut files=BTreeMap::new();let mut add=|name:&str,text:String|{files.insert(name.to_string(),text.into_bytes());};
	add("[Content_Types].xml",format!("{XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>"));
	add("_rels/.rels",relationships(&[relationship(1,"officeDocument","xl/workbook.xml",false)]));
	add("xl/workbook.xml",format!("{XML}<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{OFFICE}\"><sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"));
	add("xl/_rels/workbook.xml.rels",relationships(&[relationship(1,"worksheet","worksheets/sheet1.xml",false)]));
	let string=|cell:&str,text:&str|format!("<c r=\"{cell}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",esc(text));let series=arr(&v["series"]);let mut rows=String::from("<row r=\"1\">");rows+=&string("A1","");for(i,ser)in series.iter().enumerate(){rows+=&string(&format!("{}1",(b'B'+i as u8)as char),s(ser,"name"));}rows+="</row>";
	for(i,cat)in arr(&v["categories"]).iter().enumerate(){let r=i+2;rows+=&format!("<row r=\"{r}\">{}",string(&format!("A{r}"),cat.as_str().unwrap_or("")));for(j,ser)in series.iter().enumerate(){rows+=&format!("<c r=\"{}{r}\"><v>{}</v></c>",(b'B'+j as u8)as char,ser["values"][i]);}rows+="</row>";}
	add("xl/worksheets/sheet1.xml",format!("{XML}<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{rows}</sheetData></worksheet>"));zip_files(files)
}
