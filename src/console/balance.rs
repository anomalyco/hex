//! Console's billing drawer status, narrowed to the balance facts a remote
//! dictation client shows. Unknown fields are ignored rather than stored.

use serde::Deserialize;

pub const DRAWER_STATUS_PATH: &str = "/api/billing/drawer/status";
pub const DRAWER_STATUS_FRESH_PATH: &str = "/api/billing/drawer/status?fresh=true";
pub(crate) const BALANCE_RESPONSE_BYTES: usize = 256 * 1024;

const INVALID_RESPONSE: &str = "Console sent an invalid balance response";
const INVALID_AMOUNT: &str = "Console sent an invalid balance amount";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConsoleBalance {
    pub balance_micro_cents: Option<i128>,
    pub billing_mode: Option<String>,
    pub funded: bool,
    pub overdue: bool,
    pub auto_recharge_enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DrawerStatus {
    #[serde(default)]
    billing: Option<DrawerBilling>,
    #[serde(default)]
    auto_recharge: Option<DrawerAutoRecharge>,
    funded: bool,
    overdue: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DrawerBilling {
    #[serde(default)]
    balance_micro_cents: Option<String>,
    #[serde(default)]
    billing_mode: Option<String>,
}

#[derive(Deserialize)]
struct DrawerAutoRecharge {
    enabled: bool,
}

/// Parses GET /api/billing/drawer/status. Members without billing access get
/// `billing: null`; only owners and admins see numeric balance fields.
pub(crate) fn parse_drawer_status(bytes: &[u8]) -> Result<ConsoleBalance, String> {
    let status: DrawerStatus =
        serde_json::from_slice(bytes).map_err(|_| INVALID_RESPONSE.to_owned())?;
    let (balance_micro_cents, billing_mode) = match status.billing {
        Some(billing) => (
            parse_micro_cents(billing.balance_micro_cents)?,
            billing
                .billing_mode
                .map(|mode| mode.trim().to_owned())
                .filter(|mode| !mode.is_empty()),
        ),
        None => (None, None),
    };
    Ok(ConsoleBalance {
        balance_micro_cents,
        billing_mode,
        funded: status.funded,
        overdue: status.overdue,
        auto_recharge_enabled: status.auto_recharge.is_some_and(|auto| auto.enabled),
    })
}

fn parse_micro_cents(value: Option<String>) -> Result<Option<i128>, String> {
    match value {
        None => Ok(None),
        Some(raw) => raw
            .parse::<i128>()
            .map(Some)
            .map_err(|_| INVALID_AMOUNT.to_owned()),
    }
}

/// Formats USD micro-cents (1 USD = 100,000,000) to cents, rounding halves away
/// from zero, with a leading minus for nonzero negative amounts and commas.
pub fn format_usd_micro_cents(micro_cents: i128) -> String {
    const MICRO_CENTS_PER_CENT: u128 = 1_000_000;
    let negative = micro_cents < 0;
    let cents = (micro_cents.unsigned_abs() + MICRO_CENTS_PER_CENT / 2) / MICRO_CENTS_PER_CENT;
    let dollars = cents / 100;
    let remainder = cents % 100;
    let digits = dollars.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let sign = if negative && cents > 0 { "-" } else { "" };
    format!("{sign}${grouped}.{remainder:02}")
}

impl ConsoleBalance {
    pub fn formatted_balance(&self) -> Option<String> {
        self.balance_micro_cents.map(format_usd_micro_cents)
    }

    pub fn is_credit_mode(&self) -> bool {
        self.billing_mode.as_deref() == Some("credit")
    }
}
