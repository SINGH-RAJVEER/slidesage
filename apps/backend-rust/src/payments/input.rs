//! Preserve encoding/json's case-insensitive struct keys, repeated fields, and nulls.

use serde::{
	Deserialize, Deserializer,
	de::{self, MapAccess, SeqAccess, Visitor},
};
use std::fmt;

#[derive(Clone, Debug, Default)]
pub(super) enum Value {
	#[default]
	Null,
	Bool(bool),
	Integer(i64),
	Unsigned(u64),
	Float,
	String(String),
	Array,
	Object(Vec<(String, Value)>),
	Raw(Box<serde_json::value::RawValue>),
}

impl<'de> Deserialize<'de> for Value {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct ValueVisitor;
		impl<'de> Visitor<'de> for ValueVisitor {
			type Value = Value;
			fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
				formatter.write_str("a JSON value")
			}
			fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
				Ok(Value::Null)
			}
			fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
				Ok(Value::Bool(value))
			}
			fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
				Ok(Value::Integer(value))
			}
			fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
				Ok(Value::Unsigned(value))
			}
			fn visit_f64<E: de::Error>(self, _: f64) -> Result<Value, E> {
				Ok(Value::Float)
			}
			fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
				Ok(Value::String(value.to_owned()))
			}
			fn visit_string<E: de::Error>(self, value: String) -> Result<Value, E> {
				Ok(Value::String(value))
			}
			fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
				while input.next_element::<de::IgnoredAny>()?.is_some() {}
				Ok(Value::Array)
			}
			fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
				let mut fields = Vec::new();
				while let Some(key) = input.next_key()? {
					fields.push((key, Value::Raw(input.next_value()?)));
				}
				Ok(Value::Object(fields))
			}
		}
		deserializer.deserialize_any(ValueVisitor)
	}
}

impl Value {
	fn expanded(&self) -> Result<Self, ()> {
		match self {
			Self::Raw(raw) => serde_json::from_str(raw.get()).map_err(|_| ()),
			value => Ok(value.clone()),
		}
	}
	fn fields(&self) -> Result<Vec<(String, Self)>, ()> {
		match self.expanded()? {
			Self::Null => Ok(vec![]),
			Self::Object(fields) => Ok(fields),
			_ => Err(()),
		}
	}
	fn string(&self, destination: &mut String) -> Result<(), ()> {
		match self.expanded()? {
			Self::Null => Ok(()),
			Self::String(value) => {
				*destination = value;
				Ok(())
			}
			_ => Err(()),
		}
	}
	fn integer(&self) -> Result<Option<i64>, ()> {
		match self.expanded()? {
			Self::Null => Ok(None),
			Self::Integer(value) => Ok(Some(value)),
			Self::Unsigned(value) => i64::try_from(value).map(Some).map_err(|_| ()),
			_ => Err(()),
		}
	}
	fn boolean(&self, destination: &mut bool) -> Result<(), ()> {
		match self.expanded()? {
			Self::Null => Ok(()),
			Self::Bool(value) => {
				*destination = value;
				Ok(())
			}
			_ => Err(()),
		}
	}
}

fn fold(key: &str) -> String {
	key.chars()
		.map(|value| match value {
			'K' => 'k',
			'ſ' => 's',
			value => value.to_ascii_lowercase(),
		})
		.collect()
}

#[derive(Default)]
pub(super) struct Checkout {
	pub pack: String,
	pub quantity: Option<i64>,
}

impl Checkout {
	pub fn parse(value: &Value) -> Result<Self, ()> {
		let mut output = Self::default();
		for (field, value) in value.fields()? {
			if fold(&field).eq_ignore_ascii_case("pack") {
				value.string(&mut output.pack)?;
			} else if fold(&field).eq_ignore_ascii_case("quantity") {
				output.quantity = value.integer()?;
			} else {
				return Err(());
			}
		}
		Ok(output)
	}
}

#[derive(Default)]
pub(super) struct Verification {
	pub order_id: String,
	pub payment_id: String,
	pub signature: String,
}

impl Verification {
	pub fn parse(value: &Value) -> Result<Self, ()> {
		let mut output = Self::default();
		for (field, value) in value.fields()? {
			if fold(&field).eq_ignore_ascii_case("razorpay_order_id") {
				value.string(&mut output.order_id)?;
			} else if fold(&field).eq_ignore_ascii_case("razorpay_payment_id") {
				value.string(&mut output.payment_id)?;
			} else if fold(&field).eq_ignore_ascii_case("razorpay_signature") {
				value.string(&mut output.signature)?;
			} else {
				return Err(());
			}
		}
		Ok(output)
	}
}

#[derive(Default)]
pub(super) struct ProviderOrder {
	pub id: String,
	pub entity: String,
	pub currency: String,
	pub receipt: String,
	pub status: String,
	pub amount: i64,
	pub amount_due: i64,
	pub amount_paid: i64,
	pub partial_payment: bool,
}

impl ProviderOrder {
	pub fn parse(value: &Value) -> Result<Self, ()> {
		let mut output = Self::default();
		for (field, value) in value.fields()? {
			match fold(&field).as_str() {
				"id" => value.string(&mut output.id)?,
				"entity" => value.string(&mut output.entity)?,
				"currency" => value.string(&mut output.currency)?,
				"receipt" => value.string(&mut output.receipt)?,
				"status" => value.string(&mut output.status)?,
				"partial_payment" => value.boolean(&mut output.partial_payment)?,
				"amount" => {
					if let Some(value) = value.integer()? {
						output.amount = value;
					}
				}
				"amount_due" => {
					if let Some(value) = value.integer()? {
						output.amount_due = value;
					}
				}
				"amount_paid" => {
					if let Some(value) = value.integer()? {
						output.amount_paid = value;
					}
				}
				_ => {}
			}
		}
		Ok(output)
	}
}

#[derive(Default, Debug)]
pub(super) struct CapturedPayment {
	pub id: String,
	pub order_id: String,
	pub amount: i64,
}

#[derive(Default)]
struct ProviderPayment {
	id: String,
	order_id: String,
	entity: String,
	currency: String,
	status: String,
	amount: i64,
	captured: bool,
}

impl ProviderPayment {
	fn merge(&mut self, value: &Value) -> Result<(), ()> {
		for (field, value) in value.fields()? {
			match fold(&field).as_str() {
				"id" => value.string(&mut self.id)?,
				"order_id" => value.string(&mut self.order_id)?,
				"entity" => value.string(&mut self.entity)?,
				"currency" => value.string(&mut self.currency)?,
				"status" => value.string(&mut self.status)?,
				"captured" => value.boolean(&mut self.captured)?,
				"amount" => {
					if let Some(value) = value.integer()? {
						self.amount = value;
					}
				}
				_ => {}
			}
		}
		Ok(())
	}
	fn captured(self) -> Option<CapturedPayment> {
		if self.entity != "payment"
			|| self.id.is_empty()
			|| self.order_id.is_empty()
			|| self.amount <= 0
			|| self.currency != "INR"
			|| self.status != "captured"
			|| !self.captured
		{
			return None;
		}
		Some(CapturedPayment {
			id: self.id,
			order_id: self.order_id,
			amount: self.amount,
		})
	}
}

pub(super) fn captured_payment(value: &Value) -> Result<Option<CapturedPayment>, ()> {
	let mut payment = ProviderPayment::default();
	payment.merge(value)?;
	Ok(payment.captured())
}

pub(super) fn captured_webhook(value: &Value) -> Result<Option<CapturedPayment>, ()> {
	let mut event = String::new();
	let mut payment = ProviderPayment::default();
	for (field, value) in value.fields()? {
		if fold(&field).eq_ignore_ascii_case("event") {
			value.string(&mut event)?;
		} else if fold(&field).eq_ignore_ascii_case("payload") {
			for (field, value) in value.fields()? {
				if !fold(&field).eq_ignore_ascii_case("payment") {
					continue;
				}
				for (field, value) in value.fields()? {
					if fold(&field).eq_ignore_ascii_case("entity") {
						payment.merge(&value)?;
					}
				}
			}
		}
	}
	if event != "payment.captured" {
		return Ok(None);
	}
	payment.captured().map(Some).ok_or(())
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn repeated_fields_and_null_match_go() {
		let input =
			serde_json::from_str(r#"{"PACK":"starter","pack":null,"quantity":99,"quantity":null}"#)
				.unwrap();
		let checkout = Checkout::parse(&input).unwrap();
		assert_eq!(checkout.pack, "starter");
		assert_eq!(checkout.quantity, None);
		for body in [
			r#"{"pack":"custom","quantity":25.0}"#,
			r#"{"pack":"custom","quantity":9223372036854775808}"#,
			r#"{"pack":"starter","extra":false}"#,
			"[]",
		] {
			assert!(Checkout::parse(&serde_json::from_str(body).unwrap()).is_err());
		}
	}
	#[test]
	fn webhook_merges_repeated_struct_objects_and_checks_ignored_event_types() {
		let value = serde_json::from_str(r#"{"event":"payment.captured","payload":{"payment":{"entity":{"id":"pay_test","order_id":"order_test","entity":"payment","currency":"INR"}}},"PAYLOAD":{"payment":{"entity":{"amount":5000,"status":"captured","captured":true}}}}"#).unwrap();
		assert_eq!(captured_webhook(&value).unwrap().unwrap().amount, 5000);
		let value = serde_json::from_str(
			r#"{"event":"ignored","payload":{"payment":{"entity":{"amount":"wrong"}}}}"#,
		)
		.unwrap();
		assert!(captured_webhook(&value).is_err());
		assert!(captured_webhook(&Value::Null).unwrap().is_none());
	}
	#[test]
	fn unknown_values_are_skipped_without_numeric_coercion() {
		let value = serde_json::from_str(r#"{"event":"ignored","extra":1e400}"#).unwrap();
		assert!(captured_webhook(&value).unwrap().is_none());
		let value = serde_json::from_str(r#"{"pacK":"starter"}"#).unwrap();
		assert_eq!(Checkout::parse(&value).unwrap().pack, "starter");
		let value = serde_json::from_str(
			r#"{"event":"ignored","payload":{"payment":{"entity":{"amount":1e400}}}}"#,
		)
		.unwrap();
		assert!(captured_webhook(&value).is_err());
	}
}
