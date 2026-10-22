use super::{Error, Payload};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
	#[serde(default)]
	pub title: String,
	pub cards: Vec<PlanEntry>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct PlanEntry {
	pub position: i32,
	#[serde(default)] pub takeaway: String,
	#[serde(default)] pub role: String,
	#[serde(default)] pub layout: String,
	#[serde(default)] pub evidence: String,
	#[serde(default)] pub source_ids: Vec<String>,
	#[serde(default, skip_serializing_if="String::is_empty")] pub image_query: String,
}

// The capitalized field names and declaration order are the Go submitInput hash contract.
#[derive(Clone, Debug, Serialize)]
pub struct Input {
	#[serde(rename="Topic")] pub topic: String,
	#[serde(rename="ParentID")] pub parent_id: String,
	#[serde(rename="RetryID")] pub retry_id: String,
	#[serde(rename="SlideCount")] pub slide_count: i32,
	#[serde(rename="DetailLevel")] pub detail_level: String,
	#[serde(rename="Tonality")] pub tonality: String,
	#[serde(rename="Research")] pub research: Option<Value>,
	#[serde(rename="ResearchPayload")] pub research_payload: Option<Value>,
	#[serde(rename="AI")] pub ai: Option<crate::ai::Selection>,
	#[serde(rename="Theme",skip_serializing_if="String::is_empty")] pub theme: String,
	#[serde(rename="Plan",skip_serializing_if="Option::is_none")] pub plan: Option<Plan>,
	#[serde(rename="BaseRevision",skip_serializing_if="zero")] pub base_revision: i32,
	#[serde(rename="CardIDs",skip_serializing_if="Vec::is_empty")] pub card_ids: Vec<String>,
}
fn zero(value:&i32)->bool { *value==0 }
fn invalid(message: impl Into<String>) -> Error { Error::Invalid(message.into()) }
pub fn text(value: &Value) -> String { value.as_str().unwrap_or_default().trim().to_owned() }

impl Input {
	pub fn parse(body: &Value) -> Result<Self, Error> {
		let topic=text(&body["topic"]);
		if topic.is_empty() || topic.len()>400 { return Err(invalid("topic must contain between 1 and 400 characters")); }
		let parent_id=text(&body["parent_presentation_id"]);
		let retry_id=text(&body["retry_presentation_id"]);
		if parent_id.len()>200 || retry_id.len()>200 { return Err(invalid("presentation id must contain at most 200 characters")); }
		if !parent_id.is_empty() && !retry_id.is_empty() { return Err(invalid("parent_presentation_id and retry_presentation_id are mutually exclusive")); }
		let mut base_revision=0;
		let mut card_ids=Vec::new();
		if !parent_id.is_empty() {
			base_revision=body["base_revision"].as_i64().filter(|n|*n>0 && *n<=i32::MAX.into()).ok_or_else(||invalid("base_revision must be the positive card revision being revised"))? as i32;
			if !body["card_ids"].is_null() {
				let list=body["card_ids"].as_array().filter(|list|list.len()<=40).ok_or_else(||invalid("card_ids must be a list of at most 40 card IDs"))?;
				let mut seen=HashSet::new();
				for value in list { let id=value.as_str().filter(|id|!id.is_empty() && id.len()<=64).ok_or_else(||invalid("card_ids must hold distinct card IDs"))?; if !seen.insert(id) {return Err(invalid("card_ids must hold distinct card IDs"));} card_ids.push(id.to_owned()); }
			}
		}
		let plan=if !body["plan"].is_null() {
			if !parent_id.is_empty() {return Err(invalid("an outline can only start a new presentation"));}
			let mut plan:Plan=serde_json::from_value(body["plan"].clone()).map_err(|e|invalid(format!("plan is not a valid outline: {e}")))?;
			if plan.cards.is_empty() || plan.cards.len()>40 {return Err(invalid("plan must hold 1-40 cards"));}
			for (index,card) in plan.cards.iter_mut().enumerate(){card.position=index as i32+1;}
			Some(plan)
		} else {None};
		let slide_count=if let Some(plan)=&plan {plan.cards.len() as i32} else if body["slide_count"].is_null() && !parent_id.is_empty(){0} else {
			let minimum=if parent_id.is_empty(){5}else{1};
			body["slide_count"].as_i64().filter(|n|*n>=minimum && *n<=40).ok_or_else(||invalid(format!("slide_count must be an integer between {minimum} and 40")))? as i32
		};
		let theme=if body["theme"].is_null(){String::new()}else{
			if !parent_id.is_empty(){return Err(invalid("a theme can only style a new presentation"));}
			body["theme"].as_str().filter(|s|!s.is_empty() && s.len()<=40).ok_or_else(||invalid("theme must be a theme name"))?.to_owned()
		};
		let detail_level=if body["detail_level"].is_null(){"balanced".into()}else{text(&body["detail_level"])};
		let tonality=if body["tonality"].is_null(){"professional".into()}else{text(&body["tonality"])};
		if !["brief","concise","balanced","detailed","comprehensive"].contains(&detail_level.as_str()) || !["casual","professional","enthusiastic","persuasive"].contains(&tonality.as_str()){return Err(invalid("Invalid generation options"));}
		let ai=if body["ai"].is_null(){None}else{
			let provider=text(&body["ai"]["provider"]);let model=text(&body["ai"]["model"]);
			if !body["ai"].is_object(){return Err(invalid("ai must be an object"));}
			if !["openai","google","anthropic"].contains(&provider.as_str()) || model.is_empty(){return Err(invalid("Invalid AI model selection"));}
			Some(crate::ai::Selection{provider,model})
		};
		let research=research_options(&body["research"])?;
		let research_payload=research_payload(&body["research_payload"])?;
		Ok(Self{topic,parent_id,retry_id,slide_count,detail_level,tonality,research,research_payload,ai,theme,plan,base_revision,card_ids})
	}
	pub fn hash(&self) -> String {
		// encoding/json escapes HTML-sensitive characters even in strings.
		let encoded=serde_json::to_string(self).expect("input JSON").replace('&',"\\u0026").replace('<',"\\u003c").replace('>',"\\u003e").replace('\u{2028}',"\\u2028").replace('\u{2029}',"\\u2029");
		hex::encode(Sha256::digest(encoded.as_bytes()))
	}
	pub fn placeholder(&self)->Value {json!({"title":"Generating...","slides":[],"status":"generating","failure":{"retry":self.retry()}})}
	fn retry(&self)->Value {
		let mut retry=json!({"prompt":self.topic,"slide_count":self.slide_count,"detail_level":self.detail_level,"tonality":self.tonality,"research_enabled":self.research.is_some()||self.research_payload.is_some(),"research_payload":self.research_payload,"ai":self.ai});
		if !self.theme.is_empty(){retry["theme"]=json!(self.theme);}
		retry
	}
}
impl Payload {
	pub fn failure(&self,message:&str)->Value {
		let mut retry=json!({"prompt":self.prompt,"slide_count":self.slide_count,"detail_level":self.detail_level,"tonality":self.tonality,"research_enabled":self.research.is_some()||self.research_payload.is_some(),"research_payload":self.research_payload,"ai":self.ai});
		if !self.theme.is_empty(){retry["theme"]=json!(self.theme);}
		if let Some(plan)=&self.plan{retry["plan"]=json!(plan);}
		json!({"title":"Generation failed","slides":[],"status":"failed","failure":{"message":message,"retry":retry}})
	}
}
pub fn idempotency(value:&str)->Result<(),Error>{let key=value.trim();if key.len()<16||key.len()>128{return Err(invalid("Idempotency-Key must contain 16-128 characters"));}if !key.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_.".contains(&b)){return Err(invalid("Idempotency-Key contains invalid characters"));}Ok(())}
pub fn authorization(output:i64,prompt:&str,research:&Option<Value>,payload:&Option<Value>,repair:i64)->i64{let input=(2048+prompt.len()+serde_json::to_vec(research).unwrap().len()+serde_json::to_vec(payload).unwrap().len()+256) as i64;output+repair+(((input+3)/4+repair)*12+9)/10}
pub fn repair(count:i32)->i64 {(600+i64::from(count)*240).min(4000)}
pub fn quote(input:&Input)->i64 {let count=i64::from(input.slide_count);let base=authorization(count*810,&input.topic,&input.research,&input.research_payload,repair(input.slide_count));let batches=(count+3)/4;let per_call=(2048+input.topic.len() as i64+serde_json::to_vec(&input.research_payload).unwrap().len() as i64+count*420+3)/4;base+batches*per_call*12/10}

fn research_options(value:&Value)->Result<Option<Value>,Error>{
	if value.is_null(){return Ok(None);}if !value.is_object(){return Err(invalid("research must be an object"));}let enabled=value["enabled"].as_bool().ok_or_else(||invalid("research.enabled must be a boolean"))?;if !enabled{return Ok(None);}
	let mut result=json!({"enabled":true});
	if !value["freshness"].is_null(){let s=text(&value["freshness"]);if !["","day","week","month","year"].contains(&s.as_str()){return Err(invalid("Invalid research freshness"));}if !s.is_empty(){result["freshness"]=json!(s);}}
	for (field,min,max) in [("maxResults",1,8),("maxAgeHours",0,8760)]{if !value[field].is_null(){let n=value[field].as_i64().ok_or_else(||invalid(format!("research.{field} must be an integer")))?;if n<min||n>max{return Err(invalid(format!("research.{field} must be an integer between {min} and {max}")));}result[field]=json!(n);}}
	for field in ["includeDomains","excludeDomains"]{if !value[field].is_null(){let list=string_list(&value[field],&format!("research.{field}"),10,253)?;if !list.is_empty(){result[field]=json!(list);}}}
	for field in ["startPublishedDate","endPublishedDate"]{if !value[field].is_null(){let s=text(&value[field]);if chrono::NaiveDate::parse_from_str(&s,"%Y-%m-%d").is_err(){return Err(invalid(format!("research.{field} must be a date in YYYY-MM-DD format")));}result[field]=json!(s);}}
	if result["startPublishedDate"].as_str().zip(result["endPublishedDate"].as_str()).is_some_and(|(a,b)|a>b){return Err(invalid("research.startPublishedDate cannot be after research.endPublishedDate"));}
	Ok(Some(result))
}
fn string_list(value:&Value,field:&str,max:usize,width:usize)->Result<Vec<String>,Error>{let list=value.as_array().filter(|a|a.len()<=max).ok_or_else(||invalid(format!("{field} must contain at most {max} strings")))?;list.iter().map(|v|v.as_str().map(str::trim).filter(|s|!s.is_empty()&&s.len()<=width).map(str::to_owned).ok_or_else(||invalid(format!("{field} must contain non-empty strings of at most {width} characters")))).collect()}
fn research_payload(value:&Value)->Result<Option<Value>,Error>{
	if value.is_null(){return Ok(None);}if serde_json::to_vec(value).unwrap().len()>65536{return Err(invalid("research_payload is too large"));}if !value.is_object(){return Err(invalid("research_payload must be an object"));}
	let sources=value["sources"].as_array().filter(|a|a.len()<=8).ok_or_else(||invalid("research_payload.sources must contain at most 8 sources"))?;let mut output=Vec::new();
	for (i,source) in sources.iter().enumerate(){if !source.is_object(){return Err(invalid(format!("research_payload.sources[{i}] must be an object")));}let url=text(&source["url"]);if url.is_empty()||url.len()>2048||reqwest::Url::parse(&url).ok().is_none_or(|u|!["http","https"].contains(&u.scheme())||u.host_str().is_none()){return Err(invalid(format!("research_payload.sources[{i}].url must be an HTTP(S) URL")));}let mut item=json!({"url":url});for (field,width) in [("title",500),("snippet",2000),("retrieved_at",64),("published_date",64),("author",200),("summary",4000)]{if source[field].is_null(){continue;}let s=source[field].as_str().ok_or_else(||invalid(format!("research_payload.sources[{i}].{field} must be a string")))?.trim();if s.len()>width{return Err(invalid(format!("research_payload.sources[{i}].{field} is too long")));}if !s.is_empty(){item[field]=json!(s);}}if !source["highlights"].is_null(){let list=string_list(&source["highlights"],&format!("research_payload.sources[{i}].highlights"),8,1200)?;if !list.is_empty(){item["highlights"]=json!(list);}}output.push(item);}
	Ok(Some(json!({"sources":output})))
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test] fn bounds_and_revision_targets(){assert!(Input::parse(&json!({"topic":"topic","slide_count":4})).is_err());assert!(Input::parse(&json!({"topic":"topic","slide_count":5})).is_ok());assert!(Input::parse(&json!({"topic":"topic","parent_presentation_id":"deck","base_revision":1,"card_ids":["a","a"]})).is_err());}
	#[test] fn key_contract(){assert!(idempotency("0123456789abcdef").is_ok());assert!(idempotency("0123456789abcde/").is_err());assert!(idempotency("short").is_err());}
	#[test] fn quote_covers_bounded_repairs(){let i=Input::parse(&json!({"topic":"topic","slide_count":5})).unwrap();assert!(quote(&i)>5*810);assert_eq!(repair(40),4000);}
}
