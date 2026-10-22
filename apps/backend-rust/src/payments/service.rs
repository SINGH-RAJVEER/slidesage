use sqlx::PgPool;

use super::{input::CapturedPayment, provider::Order};

pub(super) enum Error {
	NotFound,
	Unauthorized,
	Invalid,
	Conflict,
	Database,
}

impl From<sqlx::Error> for Error {
	fn from(_: sqlx::Error) -> Self {
		Self::Database
	}
}

pub(super) struct Fulfillment {
	pub tokens: f64,
	pub balance: f64,
}
pub(super) struct VerificationOrder {
	pub amount: i64,
	pub completed: Option<Fulfillment>,
}

pub(super) async fn record_order(
	database: &PgPool,
	user_id: &str,
	order: &Order,
) -> Result<(), sqlx::Error> {
	let amount = i32::try_from(order.amount)
		.map_err(|_| sqlx::Error::Protocol("payment amount exceeds PostgreSQL integer".into()))?;
	sqlx::query!("INSERT INTO payments (id, user_id, razorpay_order_id, amount_paise, tokens_granted_millis, status) VALUES (md5(random()::text || clock_timestamp()::text), $1, $2, $3, $4, 'created')", user_id, order.id, amount, order.tokens * 1000)
		.execute(database).await?;
	Ok(())
}

pub(super) async fn verification_order(
	database: &PgPool,
	order_id: &str,
	payment_id: &str,
	expected_user_id: &str,
) -> Result<VerificationOrder, Error> {
	let row = sqlx::query!("SELECT user_id, status, razorpay_payment_id, amount_paise, tokens_granted_millis FROM payments WHERE razorpay_order_id = $1", order_id).fetch_optional(database).await?.ok_or(Error::NotFound)?;
	if row.user_id != expected_user_id {
		return Err(Error::Unauthorized);
	}
	if row.status == "paid" {
		if row.razorpay_payment_id.as_deref() != Some(payment_id) {
			return Err(Error::Conflict);
		}
		let balance = sqlx::query!(
			"SELECT balance_millis FROM users WHERE id = $1",
			row.user_id
		)
		.fetch_one(database)
		.await?
		.balance_millis;
		return Ok(VerificationOrder {
			amount: i64::from(row.amount_paise),
			completed: Some(Fulfillment {
				tokens: points(row.tokens_granted_millis),
				balance: points(balance),
			}),
		});
	}
	if row.status != "created" {
		return Err(Error::Conflict);
	}
	Ok(VerificationOrder {
		amount: i64::from(row.amount_paise),
		completed: None,
	})
}

/// Claim an order and credit its owner in one transaction. A concurrent replay
/// waits for the first transaction and returns its recorded credit without a new ledger entry.
pub(super) async fn fulfill(
	database: &PgPool,
	payment: &CapturedPayment,
	expected_user_id: &str,
) -> Result<Fulfillment, Error> {
	let mut transaction = database.begin().await?;
	// pgx encodes this parameter as PostgreSQL int4 and fails before executing
	// the query when a signed webhook amount falls outside that range.
	let amount = i32::try_from(payment.amount).map_err(|_| Error::Database)?;
	let claimed = if expected_user_id.is_empty() {
		sqlx::query!("UPDATE payments SET razorpay_payment_id = $1, status = 'paid', updated_at = NOW() WHERE razorpay_order_id = $2 AND status = 'created' AND amount_paise = $3", payment.id, payment.order_id, amount).execute(&mut *transaction).await?.rows_affected()
	} else {
		sqlx::query!("UPDATE payments SET razorpay_payment_id = $1, status = 'paid', updated_at = NOW() WHERE razorpay_order_id = $2 AND status = 'created' AND amount_paise = $3 AND user_id = $4", payment.id, payment.order_id, amount, expected_user_id).execute(&mut *transaction).await?.rows_affected()
	};
	if claimed == 1 {
		let row = sqlx::query!(
			"SELECT id, user_id, tokens_granted_millis FROM payments WHERE razorpay_order_id = $1",
			payment.order_id
		)
		.fetch_one(&mut *transaction)
		.await?;
		let balance = sqlx::query!("UPDATE users SET balance_millis = balance_millis + $1, updated_at = NOW() WHERE id = $2 RETURNING balance_millis", row.tokens_granted_millis, row.user_id).fetch_one(&mut *transaction).await?.balance_millis;
		sqlx::query!("INSERT INTO point_ledger (id, user_id, payment_id, entry_type, delta_millis, balance_after_millis) VALUES (md5(random()::text || clock_timestamp()::text), $1, $2, 'purchase_credit', $3, $4)", row.user_id, row.id, row.tokens_granted_millis, balance).execute(&mut *transaction).await?;
		transaction.commit().await?;
		return Ok(Fulfillment {
			tokens: points(row.tokens_granted_millis),
			balance: points(balance),
		});
	}
	let row = sqlx::query!("SELECT user_id, status, razorpay_payment_id, amount_paise, tokens_granted_millis FROM payments WHERE razorpay_order_id = $1", payment.order_id).fetch_optional(&mut *transaction).await?.ok_or(Error::NotFound)?;
	if !expected_user_id.is_empty() && expected_user_id != row.user_id {
		return Err(Error::Unauthorized);
	}
	if i64::from(row.amount_paise) != payment.amount {
		return Err(Error::Invalid);
	}
	if row.status != "paid" || row.razorpay_payment_id.as_deref() != Some(payment.id.as_str()) {
		return Err(Error::Conflict);
	}
	let balance = sqlx::query!(
		"SELECT balance_millis FROM users WHERE id = $1",
		row.user_id
	)
	.fetch_one(&mut *transaction)
	.await?
	.balance_millis;
	transaction.commit().await?;
	Ok(Fulfillment {
		tokens: points(row.tokens_granted_millis),
		balance: points(balance),
	})
}

fn points(value: i64) -> f64 {
	value as f64 / 1000.0
}
