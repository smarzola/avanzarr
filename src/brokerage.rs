use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[cfg(test)]
use std::sync::Mutex;

use reqwest::{Response, header::CONTENT_TYPE};
use serde_json::{Map, Value, json};
use tokio::fs::File;
use uuid::Uuid;

#[cfg(feature = "write")]
use crate::domain::{FundAllocation, InstrumentId};
#[cfg(feature = "write")]
use std::io::{self, IsTerminal};
#[cfg(feature = "write")]
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    auth::AuthManager,
    domain::{
        InstrumentType, OrderRequest, OrderSpec, PlannedCall, Reference, Task, TransactionQuery,
        body, no_input, order_body, parameters, plan_call, search_body, semantic_operation,
    },
    operation::Access,
    presentation::present,
    secrets::KeyringStore,
    service::{read_structured_response, write_event_stream, write_response},
    transport::HttpSession,
};

pub struct BrokerageService {
    manager: AuthManager,
    public_session: HttpSession,
    authenticated_session: Option<HttpSession>,
    command: &'static str,
    output: TaskOutput,
}

enum TaskOutput {
    Stdout,
    #[cfg(test)]
    Buffer(Arc<Mutex<Vec<u8>>>),
}

impl TaskOutput {
    fn present(
        &self,
        kind: &str,
        experimental: bool,
        source: &Value,
        json_output: bool,
    ) -> Result<()> {
        match self {
            Self::Stdout => present(kind, experimental, source, json_output),
            #[cfg(test)]
            Self::Buffer(buffer) => crate::presentation::present_to(
                &mut *buffer.lock().expect("test output lock is not poisoned"),
                kind,
                experimental,
                source,
                json_output,
            ),
        }
    }

    async fn stream(&self, response: Response, json_output: bool, kind: &str) -> Result<()> {
        match self {
            Self::Stdout => {
                let mut stdout = tokio::io::stdout();
                write_event_stream(response, &mut stdout, json_output, kind).await
            }
            #[cfg(test)]
            Self::Buffer(buffer) => {
                let mut bytes = Vec::new();
                write_event_stream(response, &mut bytes, json_output, kind).await?;
                buffer
                    .lock()
                    .expect("test output lock is not poisoned")
                    .extend(bytes);
                Ok(())
            }
        }
    }
}

impl BrokerageService {
    pub fn new(profile: &str) -> Result<Self> {
        Ok(Self {
            manager: AuthManager::new(profile.to_owned(), Arc::new(KeyringStore))?,
            public_session: HttpSession::empty()?,
            authenticated_session: None,
            command: "",
            output: TaskOutput::Stdout,
        })
    }

    pub async fn execute_response(&mut self, call: &PlannedCall) -> Result<Response> {
        let response = match call.operation.access() {
            Access::Public => {
                self.public_session
                    .validate_input(call.operation, &call.input)?;
                self.public_session
                    .execute(call.operation, &call.input)
                    .await?
            }
            Access::Authenticated => {
                if self.authenticated_session.is_none() {
                    self.authenticated_session = Some(self.manager.totp_session().await?);
                }
                let session = self
                    .authenticated_session
                    .as_ref()
                    .expect("authenticated session was initialized");
                session.validate_input(call.operation, &call.input)?;
                session.execute(call.operation, &call.input).await?
            }
            Access::Authentication => {
                return Err(Error::OperationUnavailable(
                    "authentication steps are not brokerage commands".into(),
                ));
            }
        };
        Ok(response)
    }

    pub async fn execute_value(&mut self, call: &PlannedCall) -> Result<Value> {
        let response = self.execute_response(call).await?;
        read_structured_response(response).await
    }

    fn persist_successful_session(&self) -> Result<()> {
        if let Some(session) = self.authenticated_session.as_ref() {
            self.manager.persist_session(session)?;
        }
        Ok(())
    }

    fn plan(
        &self,
        operation_id: &'static str,
        input: crate::transport::OperationInput,
    ) -> Result<PlannedCall> {
        let semantic = semantic_operation(operation_id)
            .ok_or_else(|| Error::OperationUnavailable(operation_id.to_owned()))?;
        let reconciliation_read = matches!(
            (self.command, operation_id),
            ("stop-loss cancel", "getStopLossOrders")
                | ("savings delete", "getAccountMonthlySavings")
                | ("watchlists add" | "watchlists remove", "getWatchlists")
        );
        if semantic.command != self.command && !reconciliation_read {
            return Err(Error::InvalidResponse(format!(
                "task {:?} cannot use operation {operation_id:?}",
                self.command,
            )));
        }
        plan_call(operation_id, input)
    }

    fn plan_supporting_read(
        operation_id: &'static str,
        input: crate::transport::OperationInput,
    ) -> Result<PlannedCall> {
        if !matches!(operation_id, "searchInstruments" | "getTradingAccounts") {
            return Err(Error::InvalidResponse(
                "task requested an undeclared supporting operation".into(),
            ));
        }
        plan_call(operation_id, input)
    }

    pub async fn resolve_orderbook(
        &mut self,
        reference: &str,
        instrument_types: &[InstrumentType],
    ) -> Result<String> {
        if let Some(id) = explicit_reference(reference, "orderbook") {
            return Ok(id.to_owned());
        }
        let search = Self::plan_supporting_read(
            "searchInstruments",
            body(search_body(reference, instrument_types, 20)),
        )?;
        let response = self.execute_value(&search).await?;
        choose_orderbook(reference, &response)
    }

    pub async fn resolve_account(
        &mut self,
        reference: &str,
        field: AccountField,
    ) -> Result<String> {
        if let Some(id) = explicit_reference(reference, field.prefix()) {
            return Ok(id.to_owned());
        }
        if matches!(field, AccountField::EncryptedId | AccountField::ScrambledId) {
            return Err(Error::InvalidInput(format!(
                "use an explicit {}:ID reference; the researched account lists do not expose this identifier",
                field.prefix()
            )));
        }
        let operation = match field {
            AccountField::AccountId | AccountField::UrlParameterId => "getTradingAccounts",
            AccountField::EncryptedId | AccountField::ScrambledId => {
                unreachable!("opaque performance identifiers were handled above")
            }
        };
        let response = self
            .execute_value(&Self::plan_supporting_read(
                operation,
                crate::domain::no_input(),
            )?)
            .await?;
        choose_account(reference, field, &response)
    }

    fn present(
        &self,
        kind: &str,
        experimental: bool,
        source: &Value,
        json_output: bool,
    ) -> Result<()> {
        self.output.present(kind, experimental, source, json_output)
    }
}

pub async fn run_task(profile: &str, task: Task, json_output: bool) -> Result<()> {
    let mut service = BrokerageService::new(profile)?;
    run_task_with_service(&mut service, task, json_output).await
}

async fn run_task_with_service(
    service: &mut BrokerageService,
    task: Task,
    json_output: bool,
) -> Result<()> {
    service.command = task.command_path();
    let result = execute_task(service, task, json_output).await;
    if result.is_ok() {
        service.persist_successful_session()?;
    }
    result
}

#[allow(clippy::too_many_lines)]
async fn execute_task(service: &mut BrokerageService, task: Task, json_output: bool) -> Result<()> {
    match task {
        Task::Overview => run_one(service, "getAccountOverview", no_input(), json_output).await,
        Task::AccountsList => run_one(service, "getTradingAccounts", no_input(), json_output).await,
        Task::PositionsList { account: None } => {
            run_one(service, "getAllAccountPositions", no_input(), json_output).await
        }
        Task::PositionsList {
            account: Some(reference),
        } => {
            let account = service
                .resolve_account(reference.as_str(), AccountField::UrlParameterId)
                .await?;
            run_one(
                service,
                "getAccountPositions",
                parameters([("urlParameterId", account)]),
                json_output,
            )
            .await
        }
        Task::TransactionsList(query) => run_transactions(service, query, json_output).await,
        Task::PerformanceValues { accounts, dates } => {
            let accounts = resolve_accounts(service, accounts, AccountField::EncryptedId).await?;
            run_one(
                service,
                "getAggregatedAccountValues",
                body(json!({
                    "encryptedAccountIds": accounts,
                    "dates": dates.iter().map(ToString::to_string).collect::<Vec<_>>(),
                })),
                json_output,
            )
            .await
        }
        Task::PerformanceChart { accounts, period } => {
            let accounts = resolve_accounts(service, accounts, AccountField::ScrambledId).await?;
            run_one(
                service,
                "getAccountPerformanceChart",
                body(json!({"scrambledAccountIds": accounts, "timePeriod": period.wire()})),
                json_output,
            )
            .await
        }
        Task::InsightsShow { accounts, period } => {
            let accounts = resolve_accounts(service, accounts, AccountField::AccountId).await?;
            run_one(
                service,
                "getInsightsReport",
                body(json!({"timePeriod": period.wire(), "accountIds": accounts})),
                json_output,
            )
            .await
        }
        Task::CreditShow { kind } => {
            run_one(
                service,
                "getCreditInfo",
                parameters([("creditType", kind.wire().into())]),
                json_output,
            )
            .await
        }
        Task::OffersList => run_one(service, "getCustomerOffers", no_input(), json_output).await,
        Task::ContractNoteDownload {
            note,
            account,
            output,
            force,
        } => run_contract_note(service, note, account, output, force, json_output).await,
        Task::InstrumentsSearch {
            query,
            mut types,
            limit,
        } => {
            if types.is_empty() {
                types = all_instrument_types();
            }
            run_one(
                service,
                "searchInstruments",
                body(search_body(query.as_str(), &types, limit)),
                json_output,
            )
            .await
        }
        Task::InstrumentsNews { instrument } => {
            run_instrument_ref(
                service,
                "getInstrumentNews",
                instrument,
                &all_instrument_types(),
                json_output,
            )
            .await
        }
        Task::InstrumentsForum { instrument } => {
            run_instrument_ref(
                service,
                "getInstrumentForum",
                instrument,
                &all_instrument_types(),
                json_output,
            )
            .await
        }
        Task::MarketMakerChart { instrument, period } => {
            let id = service
                .resolve_orderbook(
                    instrument.as_str(),
                    &[InstrumentType::Certificate, InstrumentType::Warrant],
                )
                .await?;
            run_one(
                service,
                "getMarketMakerPriceChart",
                parameters([("orderbookId", id), ("timePeriod", period.wire().into())]),
                json_output,
            )
            .await
        }
        Task::StockShow { instrument } => {
            run_stock_ref(service, "getStock", instrument, json_output).await
        }
        Task::StockDetails { instrument } => {
            run_stock_ref(service, "getStockDetails", instrument, json_output).await
        }
        Task::StockQuote { instrument } => {
            run_stock_ref(service, "getStockQuote", instrument, json_output).await
        }
        Task::StockDepth { instrument } => {
            run_stock_ref(service, "getStockOrderDepth", instrument, json_output).await
        }
        Task::StockMarket { instrument } => {
            run_stock_ref(service, "getStockMarketplace", instrument, json_output).await
        }
        Task::StockOffHours { instrument } => {
            run_stock_ref(service, "getOffHoursPrice", instrument, json_output).await
        }
        Task::StockChart { instrument, period } => {
            let id = stock_orderbook(service, &instrument).await?;
            run_one(
                service,
                "getStockPriceChart",
                parameters([("orderbookId", id), ("timePeriod", period.wire().into())]),
                json_output,
            )
            .await
        }
        Task::StockCompare {
            instrument,
            other,
            period,
        } => {
            let first = stock_orderbook(service, &instrument).await?;
            let other = stock_orderbook(service, &other).await?;
            run_one(
                service,
                "compareStockPriceCharts",
                parameters([
                    ("orderbookId", first),
                    ("compareOrderbookId", other),
                    ("timePeriod", period.wire().into()),
                ]),
                json_output,
            )
            .await
        }
        Task::StockAnalysis { instrument } => {
            run_one(
                service,
                "getStockAnalysis",
                parameters([("instrumentId", instrument.into_string())]),
                json_output,
            )
            .await
        }
        Task::StockTrading { instrument } => {
            let id = stock_orderbook(service, &instrument).await?;
            run_workflow(
                service,
                "trading-instrument",
                [
                    (
                        "orderbook",
                        service.plan(
                            "getTradingOrderbook",
                            parameters([("orderbookId", id.clone())]),
                        )?,
                    ),
                    (
                        "market",
                        service.plan("getTradingMarketData", parameters([("orderbookId", id)]))?,
                    ),
                ],
                json_output,
            )
            .await
        }
        Task::CertificateShow { instrument } => {
            run_instrument_ref(
                service,
                "getCertificate",
                instrument,
                &[InstrumentType::Certificate],
                json_output,
            )
            .await
        }
        Task::CertificateDetails { instrument } => {
            run_instrument_ref(
                service,
                "getCertificateDetails",
                instrument,
                &[InstrumentType::Certificate],
                json_output,
            )
            .await
        }
        Task::WarrantShow { instrument } => {
            run_instrument_ref(
                service,
                "getWarrant",
                instrument,
                &[InstrumentType::Warrant],
                json_output,
            )
            .await
        }
        Task::WarrantDetails { instrument } => {
            run_instrument_ref(
                service,
                "getWarrantDetails",
                instrument,
                &[InstrumentType::Warrant],
                json_output,
            )
            .await
        }
        Task::EtfShow { instrument } => {
            run_one(
                service,
                "getEtfDetails",
                parameters([("instrumentId", instrument.into_string())]),
                json_output,
            )
            .await
        }
        Task::FundShow { fund } => {
            run_one(
                service,
                "getFundInfo",
                parameters([("instrumentId", fund.into_string())]),
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::FundBuy {
            fund,
            account,
            amount,
        } => {
            let account = service
                .resolve_account(account.as_str(), AccountField::AccountId)
                .await?;
            let fund = service
                .resolve_orderbook(fund.as_str(), &[InstrumentType::Fund])
                .await?;
            run_one(
                service,
                "buyFund",
                body(json!({
                    "orderbookId": fund,
                    "accountId": account,
                    "amount": amount.as_json_number()?,
                })),
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::FundSell {
            fund,
            account,
            units,
        } => {
            let account = service
                .resolve_account(account.as_str(), AccountField::AccountId)
                .await?;
            let fund = service
                .resolve_orderbook(fund.as_str(), &[InstrumentType::Fund])
                .await?;
            run_one(
                service,
                "sellFund",
                body(json!({
                    "orderbookId": fund,
                    "accountId": account,
                    "volume": units.as_json_number()?,
                })),
                json_output,
            )
            .await
        }
        Task::OrdersList => run_one(service, "getOrders", no_input(), json_output).await,
        Task::OrderShow { order, account } => {
            let account = service
                .resolve_account(account.as_str(), AccountField::AccountId)
                .await?;
            run_one(
                service,
                "getOrder",
                parameters([("orderId", order.into_string()), ("cAccountId", account)]),
                json_output,
            )
            .await
        }
        Task::OrderPreview {
            order,
            isin,
            currency,
            market,
        } => run_order_preview(service, order, isin, currency, market, json_output).await,
        #[cfg(feature = "write")]
        Task::OrderPlace { order } => {
            let (account, instrument) = resolve_order_refs(service, &order).await?;
            let request_id = Uuid::new_v4().to_string();
            let request = order_body(&OrderRequest {
                request_id: &request_id,
                account: &account,
                instrument: &instrument,
                side: order.side,
                price: &order.price,
                volume: order.quantity,
                valid_until: order.valid_until.as_ref(),
                condition: order.condition,
            })?;
            run_one(service, "placeOrder", body(request), json_output).await
        }
        #[cfg(feature = "write")]
        Task::OrderUpdate {
            order,
            account,
            price,
            quantity,
            valid_until,
        } => {
            let account = service
                .resolve_account(account.as_str(), AccountField::AccountId)
                .await?;
            run_one(
                service,
                "modifyOrder",
                body(json!({
                    "orderId": order.as_str(),
                    "price": price.as_json_number()?,
                    "volume": quantity,
                    "accountId": account,
                    "validUntil": valid_until.map(|date| date.to_string()),
                })),
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::OrderCancel { order, account } => {
            let account = service
                .resolve_account(account.as_str(), AccountField::AccountId)
                .await?;
            run_one(
                service,
                "deleteOrder",
                body(json!({"accountId": account, "orderId": order.as_str()})),
                json_output,
            )
            .await
        }
        Task::DealsList => run_one(service, "getDeals", no_input(), json_output).await,
        Task::StopLossList => run_one(service, "getStopLossOrders", no_input(), json_output).await,
        Task::StopLossShow { rule, account } => {
            run_stop_loss_ref(service, "getStopLossOrder", rule, account, json_output).await
        }
        #[cfg(feature = "write")]
        Task::StopLossCreate { spec } => {
            let request = stop_loss_body(service, &spec).await?;
            run_one(service, "placeStopLossOrder", body(request), json_output).await
        }
        #[cfg(feature = "write")]
        Task::StopLossUpdate {
            rule,
            spec,
            trigger_all_children,
        } => {
            let mut request = stop_loss_body(service, &spec).await?;
            let object = request
                .as_object_mut()
                .expect("stop-loss request is an object");
            object.insert("stoplossOrderId".into(), Value::String(rule.into_string()));
            object.insert(
                "triggerAllChildren".into(),
                Value::Bool(trigger_all_children),
            );
            run_one(service, "modifyStopLossOrder", body(request), json_output).await
        }
        #[cfg(feature = "write")]
        Task::StopLossCancel { rule, account } => {
            delete_stop_loss(service, rule, account, json_output).await
        }
        Task::WatchlistsList => run_one(service, "getWatchlists", no_input(), json_output).await,
        #[cfg(feature = "write")]
        Task::WatchlistAdd {
            watchlist,
            instrument,
        } => {
            run_watchlist_change(
                service,
                "addToWatchlist",
                watchlist,
                instrument,
                true,
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::WatchlistRemove {
            watchlist,
            instrument,
        } => {
            run_watchlist_change(
                service,
                "removeFromWatchlist",
                watchlist,
                instrument,
                false,
                json_output,
            )
            .await
        }
        Task::SavingsList { account: None } => {
            run_one(service, "getMonthlySavings", no_input(), json_output).await
        }
        Task::SavingsList {
            account: Some(account),
        } => {
            let account = service
                .resolve_account(account.as_str(), AccountField::AccountId)
                .await?;
            run_one(
                service,
                "getAccountMonthlySavings",
                parameters([("accountId", account)]),
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::SavingsCreate {
            account,
            amount,
            debit_day,
            fund_day,
            funds,
        } => {
            run_savings_create(
                service,
                account,
                amount,
                debit_day,
                fund_day,
                funds,
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::SavingsPause { saving, account } => {
            run_saving_change(service, "pauseMonthlySaving", saving, account, json_output).await
        }
        #[cfg(feature = "write")]
        Task::SavingsResume { saving, account } => {
            run_saving_change(service, "resumeMonthlySaving", saving, account, json_output).await
        }
        #[cfg(feature = "write")]
        Task::SavingsDelete { saving, account } => {
            delete_saving(service, saving, account, json_output).await
        }
        Task::IdeasList => run_one(service, "getInspirationLists", no_input(), json_output).await,
        Task::IdeaShow { list } => {
            run_one(
                service,
                "getInspirationList",
                parameters([("listId", list.into_string())]),
                json_output,
            )
            .await
        }
        Task::AlertsList { instrument } => {
            let id = stock_orderbook(service, &instrument).await?;
            run_one(
                service,
                "getPriceAlerts",
                parameters([("orderbookId", id)]),
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::AlertCreate {
            instrument,
            price,
            until,
            push,
            email,
            sms,
        } => {
            if !push && !email && !sms {
                return Err(Error::InvalidInput(
                    "select at least one alert channel".into(),
                ));
            }
            let id = stock_orderbook(service, &instrument).await?;
            run_one(
                service,
                "createPriceAlert",
                crate::transport::OperationInput {
                    parameters: BTreeMap::from([("orderbookId".into(), vec![id])]),
                    body: Some(json!({
                        "price": price.as_json_number()?,
                        "validUntil": until.as_str(),
                        "notification": push,
                        "email": email,
                        "sms": sms,
                    })),
                },
                json_output,
            )
            .await
        }
        #[cfg(feature = "write")]
        Task::AlertDelete { alert, instrument } => {
            let id = stock_orderbook(service, &instrument).await?;
            run_one(
                service,
                "deletePriceAlert",
                parameters([("orderbookId", id), ("alertId", alert.into_string())]),
                json_output,
            )
            .await
        }
        Task::StreamDepth { instrument, after } => {
            let id = stock_orderbook(service, &instrument).await?;
            run_stream(
                service,
                "streamOrderDepth",
                stream_parameters(Some(id), after),
                json_output,
            )
            .await
        }
        Task::StreamOrders { after } => {
            run_stream(
                service,
                "streamOrders",
                stream_parameters(None, after),
                json_output,
            )
            .await
        }
        Task::StreamStopLoss { after } => {
            run_stream(
                service,
                "streamStopLossOrders",
                stream_parameters(None, after),
                json_output,
            )
            .await
        }
    }
}

async fn run_one(
    service: &mut BrokerageService,
    operation: &'static str,
    input: crate::transport::OperationInput,
    json_output: bool,
) -> Result<()> {
    let call = service.plan(operation, input)?;
    let value = service.execute_value(&call).await?;
    #[cfg(feature = "write")]
    validate_mutation_result(operation, &value)?;
    service.present(call.kind, true, &value, json_output)
}

#[cfg(feature = "write")]
fn validate_mutation_result(operation: &str, value: &Value) -> Result<()> {
    let field = match operation {
        "placeOrder" | "modifyOrder" | "deleteOrder" => Some("orderRequestStatus"),
        "placeStopLossOrder" | "modifyStopLossOrder" => Some("status"),
        _ => None,
    };
    let Some(field) = field else {
        return Ok(());
    };
    let status = value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::InvalidResponse(format!("mutation response is missing {field}")))?;
    if status == "SUCCESS" {
        Ok(())
    } else {
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Avanza rejected the change");
        Err(Error::MutationRejected(message.to_owned()))
    }
}

async fn run_workflow<const N: usize>(
    service: &mut BrokerageService,
    kind: &str,
    calls: [(&str, PlannedCall); N],
    json_output: bool,
) -> Result<()> {
    let mut source = Map::new();
    for (name, call) in calls {
        source.insert(name.to_owned(), service.execute_value(&call).await?);
    }
    service.present(kind, true, &Value::Object(source), json_output)
}

async fn run_transactions(
    service: &mut BrokerageService,
    query: TransactionQuery,
    json_output: bool,
) -> Result<()> {
    let mut values = BTreeMap::<String, Vec<String>>::from([
        ("from".into(), vec![query.from.to_string()]),
        ("to".into(), vec![query.to.to_string()]),
    ]);
    for account in query.accounts {
        values.entry("accountIds".into()).or_default().push(
            service
                .resolve_account(account.as_str(), AccountField::UrlParameterId)
                .await?,
        );
    }
    if let Some(limit) = query.limit {
        values.insert("maxElements".into(), vec![limit.to_string()]);
    }
    if query.include_result {
        values.insert("includeResult".into(), vec!["true".into()]);
    }
    if let Some(kind) = query.transaction_type {
        values.insert("transactionTypes".into(), vec![kind.into_string()]);
    }
    if let Some(isin) = query.isin {
        values.insert("isin".into(), vec![isin.into_string()]);
    }
    run_one(
        service,
        "getTransactions",
        crate::transport::OperationInput {
            parameters: values,
            body: None,
        },
        json_output,
    )
    .await
}

async fn resolve_accounts(
    service: &mut BrokerageService,
    references: Vec<Reference>,
    field: AccountField,
) -> Result<Vec<String>> {
    let mut resolved = Vec::with_capacity(references.len());
    for reference in references {
        resolved.push(service.resolve_account(reference.as_str(), field).await?);
    }
    Ok(resolved)
}

fn all_instrument_types() -> Vec<InstrumentType> {
    vec![
        InstrumentType::Stock,
        InstrumentType::Fund,
        InstrumentType::Bond,
        InstrumentType::Option,
        InstrumentType::FutureForward,
        InstrumentType::Certificate,
        InstrumentType::Warrant,
        InstrumentType::ExchangeTradedFund,
        InstrumentType::Index,
        InstrumentType::PremiumBond,
        InstrumentType::SubscriptionOption,
        InstrumentType::EquityLinkedBond,
        InstrumentType::Convertible,
    ]
}

async fn stock_orderbook(service: &mut BrokerageService, reference: &Reference) -> Result<String> {
    service
        .resolve_orderbook(reference.as_str(), &[InstrumentType::Stock])
        .await
}

async fn run_stock_ref(
    service: &mut BrokerageService,
    operation: &'static str,
    reference: Reference,
    json_output: bool,
) -> Result<()> {
    let id = stock_orderbook(service, &reference).await?;
    run_one(
        service,
        operation,
        parameters([("orderbookId", id)]),
        json_output,
    )
    .await
}

async fn run_instrument_ref(
    service: &mut BrokerageService,
    operation: &'static str,
    reference: Reference,
    types: &[InstrumentType],
    json_output: bool,
) -> Result<()> {
    let id = service.resolve_orderbook(reference.as_str(), types).await?;
    run_one(
        service,
        operation,
        parameters([("orderbookId", id)]),
        json_output,
    )
    .await
}

async fn run_contract_note(
    service: &mut BrokerageService,
    note: Reference,
    account: Reference,
    output_path: PathBuf,
    force: bool,
    json_output: bool,
) -> Result<()> {
    let output = prepare_output(&output_path, force)?;
    let account = service
        .resolve_account(account.as_str(), AccountField::UrlParameterId)
        .await?;
    let call = service.plan(
        "downloadContractNote",
        parameters([("urlParameterId", account), ("noteId", note.into_string())]),
    )?;
    let response = service.execute_response(&call).await?;
    if !response.status().is_success() {
        return Err(Error::Api(response.status().as_u16()));
    }
    if !is_pdf_response(&response) {
        return Err(Error::InvalidResponse(
            "contract note response is not an application/pdf document".into(),
        ));
    }
    write_download(response, output).await?;
    let bytes = std::fs::metadata(&output_path).map_err(Error::Io)?.len();
    service.present(
        "contract-note",
        false,
        &json!({"path": output_path, "bytes": bytes, "content_type": "application/pdf"}),
        json_output,
    )
}

fn is_pdf_response(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/pdf"))
}

struct PreparedOutput {
    temporary: tempfile::NamedTempFile,
    destination: PathBuf,
    force: bool,
}

fn prepare_output(path: &Path, force: bool) -> Result<PreparedOutput> {
    if path.try_exists().map_err(Error::Io)? {
        if !path.is_file() {
            return Err(Error::InvalidInput(
                "output path exists and is not a regular file".into(),
            ));
        }
        if !force {
            return Err(Error::InvalidInput(
                "output file already exists; use --force to replace it".into(),
            ));
        }
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temporary = tempfile::Builder::new()
        .prefix(".avanzarr-")
        .tempfile_in(parent)
        .map_err(Error::Io)?;
    Ok(PreparedOutput {
        temporary,
        destination: path.to_owned(),
        force,
    })
}

async fn write_download(response: Response, mut output: PreparedOutput) -> Result<()> {
    let writer = output.temporary.reopen().map_err(Error::Io)?;
    let mut file = File::from_std(writer);
    write_response(response, &mut file).await?;
    tokio::io::AsyncWriteExt::flush(&mut file)
        .await
        .map_err(Error::Io)?;
    drop(file);
    output
        .temporary
        .as_file_mut()
        .sync_all()
        .map_err(Error::Io)?;
    let result = if output.force {
        output.temporary.persist(&output.destination).map(|_| ())
    } else {
        output
            .temporary
            .persist_noclobber(&output.destination)
            .map(|_| ())
    };
    result.map_err(|error| Error::Io(error.error))
}

async fn resolve_order_refs(
    service: &mut BrokerageService,
    order: &OrderSpec,
) -> Result<(String, String)> {
    let account = service
        .resolve_account(order.account.as_str(), AccountField::AccountId)
        .await?;
    let instrument = stock_orderbook(service, &order.instrument).await?;
    Ok((account, instrument))
}

async fn run_order_preview(
    service: &mut BrokerageService,
    order: OrderSpec,
    isin: Reference,
    currency: Reference,
    market: Reference,
    json_output: bool,
) -> Result<()> {
    let (account, instrument) = resolve_order_refs(service, &order).await?;
    let request_id = Uuid::new_v4().to_string();
    let mut request = order_body(&OrderRequest {
        request_id: &request_id,
        account: &account,
        instrument: &instrument,
        side: order.side,
        price: &order.price,
        volume: order.quantity,
        valid_until: order.valid_until.as_ref(),
        condition: order.condition,
    })?;
    let object = request
        .as_object_mut()
        .expect("order request is always an object");
    object.insert("isin".into(), Value::String(isin.into_string()));
    object.insert("currency".into(), Value::String(currency.into_string()));
    object.insert("marketPlace".into(), Value::String(market.into_string()));
    let fee = json!({
        "accountId": account,
        "orderbookId": instrument,
        "price": order.price.as_str(),
        "volume": order.quantity.to_string(),
        "side": order.side.wire(),
    });
    run_workflow(
        service,
        "order-preview",
        [
            ("validation", service.plan("validateOrder", body(request))?),
            ("fee", service.plan("getPreliminaryFee", body(fee))?),
        ],
        json_output,
    )
    .await
}

async fn run_stop_loss_ref(
    service: &mut BrokerageService,
    operation: &'static str,
    rule: Reference,
    account: Reference,
    json_output: bool,
) -> Result<()> {
    let account = service
        .resolve_account(account.as_str(), AccountField::UrlParameterId)
        .await?;
    run_one(
        service,
        operation,
        parameters([
            ("accountUrlParameterId", account),
            ("stoplossOrderId", rule.into_string()),
        ]),
        json_output,
    )
    .await
}

#[cfg(feature = "write")]
async fn run_watchlist_change(
    service: &mut BrokerageService,
    operation: &'static str,
    watchlist: Reference,
    instrument: InstrumentId,
    expected_present: bool,
    json_output: bool,
) -> Result<()> {
    let watchlist = watchlist.into_string();
    let instrument = instrument.into_string();
    let change = service.plan(
        operation,
        parameters([
            ("watchlistId", watchlist.clone()),
            ("instrumentId", instrument.clone()),
        ]),
    )?;
    let _ = service.execute_value(&change).await?;
    let readback = service
        .execute_value(&service.plan("getWatchlists", no_input())?)
        .await?;
    verify_watchlist_membership(&readback, &watchlist, &instrument, expected_present)?;
    service.present(
        "watchlist-result",
        true,
        &json!({
            "updated": true,
            "watchlist": watchlist,
            "instrument": instrument,
            "present": expected_present,
            "readback": readback,
        }),
        json_output,
    )
}

#[cfg(feature = "write")]
fn verify_watchlist_membership(
    value: &Value,
    watchlist: &str,
    instrument: &str,
    expected_present: bool,
) -> Result<()> {
    let lists = value.as_array().ok_or_else(|| {
        Error::InvalidResponse("watchlist readback is not a root collection".into())
    })?;
    let mut selected = None;
    for list in lists {
        let object = list.as_object().ok_or_else(|| {
            Error::InvalidResponse("watchlist readback contains a non-object item".into())
        })?;
        let id = string_field(object, &["watchListId", "watchlistId", "id"]).ok_or_else(|| {
            Error::InvalidResponse(
                "watchlist readback contains an item without a recognized identifier".into(),
            )
        })?;
        if id == watchlist && selected.replace(object).is_some() {
            return Err(Error::InvalidResponse(
                "watchlist readback contains duplicate target identifiers".into(),
            ));
        }
    }

    let Some(selected) = selected else {
        return if expected_present {
            Err(Error::MutationRejected(format!(
                "watchlist {watchlist:?} is absent after add"
            )))
        } else {
            Ok(())
        };
    };

    let mut observed_collection = false;
    let mut present = false;
    for key in ["instrumentIds", "orderbookIds", "orderbooks"] {
        let Some(items) = selected.get(key) else {
            continue;
        };
        observed_collection = true;
        let items = items.as_array().ok_or_else(|| {
            Error::InvalidResponse(format!(
                "watchlist readback field {key:?} is not a collection"
            ))
        })?;
        for item in items {
            let id = watchlist_instrument_id(item).ok_or_else(|| {
                Error::InvalidResponse(
                    "watchlist readback contains an item without a recognized instrument identifier"
                        .into(),
                )
            })?;
            if id == instrument {
                present = true;
            }
        }
    }
    if !observed_collection {
        return Err(Error::InvalidResponse(
            "watchlist readback does not expose a recognized instrument collection".into(),
        ));
    }
    if present != expected_present {
        let state = if expected_present {
            "absent"
        } else {
            "present"
        };
        return Err(Error::MutationRejected(format!(
            "instrument {instrument:?} is still {state} after the watchlist change"
        )));
    }
    Ok(())
}

#[cfg(feature = "write")]
fn watchlist_instrument_id(value: &Value) -> Option<&str> {
    value.as_str().or_else(|| {
        value.as_object().and_then(|object| {
            string_field(
                object,
                &["instrumentId", "orderbookId", "orderBookId", "id"],
            )
        })
    })
}

#[cfg(feature = "write")]
async fn delete_stop_loss(
    service: &mut BrokerageService,
    rule: Reference,
    account: Reference,
    json_output: bool,
) -> Result<()> {
    let account = service
        .resolve_account(account.as_str(), AccountField::UrlParameterId)
        .await?;
    let rule = rule.into_string();
    let delete = service.plan(
        "deleteStopLossOrder",
        parameters([
            ("accountUrlParameterId", account),
            ("stoplossOrderId", rule.clone()),
        ]),
    )?;
    let _ = service.execute_value(&delete).await?;
    let readback = service
        .execute_value(&service.plan("getStopLossOrders", no_input())?)
        .await?;
    verify_absent(&readback, &rule, &["id", "stoplossOrderId"], &[])?;
    service.present(
        "stop-loss-result",
        true,
        &json!({"deleted": true, "id": rule, "readback": readback}),
        json_output,
    )
}

#[cfg(feature = "write")]
async fn stop_loss_body(
    service: &mut BrokerageService,
    spec: &crate::domain::StopLossSpec,
) -> Result<Value> {
    let account = service
        .resolve_account(spec.account.as_str(), AccountField::AccountId)
        .await?;
    let instrument = stock_orderbook(service, &spec.instrument).await?;
    Ok(json!({
        "parentStopLossId": spec.parent.as_ref().map_or("", Reference::as_str),
        "accountId": account,
        "orderBookId": instrument,
        "stopLossTrigger": {
            "type": spec.trigger.wire(),
            "value": spec.trigger_value.as_json_number()?,
            "valueType": spec.trigger_value_kind.wire(),
            "validUntil": spec.trigger_until.as_str(),
            "triggerOnMarketMakerQuote": spec.market_maker_quote,
        },
        "stopLossOrderEvent": {
            "type": spec.side.wire(),
            "price": spec.price.as_json_number()?,
            "volume": spec.quantity,
            "validDays": spec.valid_days,
            "priceType": spec.price_kind.wire(),
            "shortSellingAllowed": spec.short_selling,
        },
    }))
}

#[cfg(feature = "write")]
async fn run_savings_create(
    service: &mut BrokerageService,
    account: Reference,
    amount: u64,
    debit_day: u8,
    fund_day: u8,
    funds: Vec<FundAllocation>,
    json_output: bool,
) -> Result<()> {
    validate_savings_schedule(debit_day, fund_day, &funds)?;
    if !io::stdin().is_terminal() {
        return Err(Error::InvalidInput(
            "monthly-saving creation requires an interactive terminal for the external account"
                .into(),
        ));
    }
    let external = Zeroizing::new(
        rpassword::prompt_password("External clearing and account: ").map_err(Error::Io)?,
    );
    if external.is_empty() {
        return Err(Error::InvalidInput(
            "external account cannot be empty".into(),
        ));
    }
    let account = service
        .resolve_account(account.as_str(), AccountField::AccountId)
        .await?;
    let distributions = resolve_fund_allocations(service, funds).await?;
    run_one(
        service,
        "createMonthlySaving",
        crate::transport::OperationInput {
            parameters: BTreeMap::from([("accountId".into(), vec![account])]),
            body: Some(json!({
                "amount": amount,
                "autogiro": {"dayOfMonth": debit_day, "externalClearingAndAccount": external.as_str()},
                "fundDistribution": {"dayOfMonth": fund_day, "fundDistributions": distributions},
            })),
        },
        json_output,
    )
    .await
}

#[cfg(feature = "write")]
async fn resolve_fund_allocations(
    service: &mut BrokerageService,
    funds: Vec<FundAllocation>,
) -> Result<BTreeMap<String, u8>> {
    let mut distributions = BTreeMap::new();
    for allocation in funds {
        let id = service
            .resolve_orderbook(allocation.fund.as_str(), &[InstrumentType::Fund])
            .await?;
        insert_fund_distribution(&mut distributions, id, allocation.percent)?;
    }
    Ok(distributions)
}

#[cfg(feature = "write")]
fn insert_fund_distribution(
    distributions: &mut BTreeMap<String, u8>,
    fund: String,
    percent: u8,
) -> Result<()> {
    if distributions.insert(fund, percent).is_some() {
        return Err(Error::InvalidInput(
            "fund references resolve to the same orderbook".into(),
        ));
    }
    Ok(())
}

#[cfg(feature = "write")]
fn validate_savings_schedule(debit_day: u8, fund_day: u8, funds: &[FundAllocation]) -> Result<()> {
    if debit_day >= fund_day {
        return Err(Error::InvalidInput(
            "debit day must be before fund purchase day".into(),
        ));
    }
    let unique = funds
        .iter()
        .map(|value| &value.fund)
        .collect::<BTreeSet<_>>();
    if unique.len() != funds.len() {
        return Err(Error::InvalidInput("each fund may appear only once".into()));
    }
    let total = funds
        .iter()
        .map(|value| u16::from(value.percent))
        .sum::<u16>();
    if total != 100 {
        return Err(Error::InvalidInput(
            "fund percentages must add up to 100".into(),
        ));
    }
    Ok(())
}

#[cfg(feature = "write")]
async fn run_saving_change(
    service: &mut BrokerageService,
    operation: &'static str,
    saving: Reference,
    account: Reference,
    json_output: bool,
) -> Result<()> {
    let account = service
        .resolve_account(account.as_str(), AccountField::AccountId)
        .await?;
    run_one(
        service,
        operation,
        parameters([("accountId", account), ("savingId", saving.into_string())]),
        json_output,
    )
    .await
}

#[cfg(feature = "write")]
async fn delete_saving(
    service: &mut BrokerageService,
    saving: Reference,
    account: Reference,
    json_output: bool,
) -> Result<()> {
    let account = service
        .resolve_account(account.as_str(), AccountField::AccountId)
        .await?;
    let saving = saving.into_string();
    let delete = service.plan(
        "deleteMonthlySaving",
        parameters([("accountId", account.clone()), ("savingId", saving.clone())]),
    )?;
    let _ = service.execute_value(&delete).await?;
    let readback = service
        .execute_value(&service.plan(
            "getAccountMonthlySavings",
            parameters([("accountId", account)]),
        )?)
        .await?;
    verify_absent(
        &readback,
        &saving,
        &["id", "savingId", "monthlySavingId"],
        &["savings", "monthlySavings"],
    )?;
    service.present(
        "monthly-saving-result",
        true,
        &json!({"deleted": true, "id": saving, "readback": readback}),
        json_output,
    )
}

#[cfg(feature = "write")]
fn verify_absent(
    value: &Value,
    target: &str,
    id_keys: &[&str],
    collection_keys: &[&str],
) -> Result<()> {
    let mut collections = Vec::new();
    if collection_keys.is_empty() {
        collections.push(value.as_array().ok_or_else(|| {
            Error::InvalidResponse(
                "deletion readback does not expose the expected root collection".into(),
            )
        })?);
    } else {
        collect_named_collections(value, collection_keys, &mut collections)?;
        if collections.is_empty() {
            return Err(Error::InvalidResponse(
                "deletion readback does not expose the expected named collection".into(),
            ));
        }
    }

    for collection in collections {
        for item in collection {
            let object = item.as_object().ok_or_else(|| {
                Error::InvalidResponse(
                    "deletion readback collection contains an unidentifiable item".into(),
                )
            })?;
            let identifiers = id_keys
                .iter()
                .filter_map(|key| object.get(*key).and_then(Value::as_str))
                .collect::<Vec<_>>();
            if identifiers.is_empty() {
                return Err(Error::InvalidResponse(
                    "deletion readback collection contains an item without a recognized identifier"
                        .into(),
                ));
            }
            if identifiers.contains(&target) {
                return Err(Error::MutationRejected(format!(
                    "{target:?} is still present after deletion"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(feature = "write")]
fn collect_named_collections<'a>(
    value: &'a Value,
    collection_keys: &[&str],
    collections: &mut Vec<&'a Vec<Value>>,
) -> Result<()> {
    let Some(object) = value.as_object() else {
        return Ok(());
    };
    for (key, value) in object {
        if collection_keys.contains(&key.as_str()) {
            collections.push(value.as_array().ok_or_else(|| {
                Error::InvalidResponse(format!(
                    "deletion readback field {key:?} is not a collection"
                ))
            })?);
        } else if value.is_object() {
            collect_named_collections(value, collection_keys, collections)?;
        }
    }
    Ok(())
}

async fn run_stream(
    service: &mut BrokerageService,
    operation: &'static str,
    input: crate::transport::OperationInput,
    json_output: bool,
) -> Result<()> {
    let call = service.plan(operation, input)?;
    let response = service.execute_response(&call).await?;
    service
        .output
        .stream(response, json_output, call.kind)
        .await
}

fn stream_parameters(
    orderbook: Option<String>,
    after: Option<Reference>,
) -> crate::transport::OperationInput {
    let mut parameters = BTreeMap::new();
    if let Some(orderbook) = orderbook {
        parameters.insert("orderbookId".into(), vec![orderbook]);
    }
    if let Some(after) = after {
        parameters.insert("Last-Event-ID".into(), vec![after.into_string()]);
    }
    crate::transport::OperationInput {
        parameters,
        body: None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountField {
    AccountId,
    UrlParameterId,
    EncryptedId,
    ScrambledId,
}

impl AccountField {
    const fn keys(self) -> &'static [&'static str] {
        match self {
            Self::AccountId => &["accountId"],
            Self::UrlParameterId => &["urlParameterId"],
            Self::EncryptedId => &["encryptedAccountId", "encryptedId"],
            Self::ScrambledId => &["scrambledAccountId", "scrambledId"],
        }
    }

    const fn prefix(self) -> &'static str {
        match self {
            Self::AccountId => "account",
            Self::UrlParameterId => "account-url",
            Self::EncryptedId => "account-encrypted",
            Self::ScrambledId => "account-scrambled",
        }
    }
}

fn explicit_reference<'a>(reference: &'a str, prefix: &str) -> Option<&'a str> {
    let (given, value) = reference.split_once(':')?;
    (given.eq_ignore_ascii_case(prefix) && !value.is_empty()).then_some(value)
}

fn choose_orderbook(reference: &str, response: &Value) -> Result<String> {
    let mut candidates = Vec::<Candidate>::new();
    visit_objects(response, &mut |object| {
        let Some(id) = string_field(object, &["orderBookId", "orderbookId"]) else {
            return;
        };
        let labels = [
            "tickerSymbol",
            "symbol",
            "title",
            "name",
            "description",
            "isin",
        ]
        .iter()
        .filter_map(|key| object.get(*key).and_then(Value::as_str))
        .map(str::to_owned)
        .collect::<Vec<_>>();
        candidates.push(Candidate {
            id: id.to_owned(),
            labels,
        });
    });
    choose_candidate(reference, &candidates, "instrument")
}

fn choose_account(reference: &str, field: AccountField, response: &Value) -> Result<String> {
    let mut candidates = Vec::<Candidate>::new();
    visit_objects(response, &mut |object| {
        let Some(id) = string_field(object, field.keys()) else {
            return;
        };
        let labels = ["name", "accountName", "accountTypeName"]
            .iter()
            .filter_map(|key| object.get(*key).and_then(Value::as_str))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        candidates.push(Candidate {
            id: id.to_owned(),
            labels,
        });
    });
    choose_candidate(reference, &candidates, "account")
}

#[derive(Debug)]
struct Candidate {
    id: String,
    labels: Vec<String>,
}

fn choose_candidate(reference: &str, candidates: &[Candidate], kind: &str) -> Result<String> {
    let exact_ids = candidates
        .iter()
        .filter(|candidate| candidate.id == reference)
        .map(|candidate| candidate.id.clone())
        .collect::<BTreeSet<_>>();
    if exact_ids.len() == 1 {
        return Ok(exact_ids.into_iter().next().expect("set has one item"));
    }
    let exact_labels = candidates
        .iter()
        .filter(|candidate| {
            candidate
                .labels
                .iter()
                .any(|label| label.eq_ignore_ascii_case(reference))
        })
        .map(|candidate| candidate.id.clone())
        .collect::<BTreeSet<_>>();
    if exact_labels.len() == 1 {
        return Ok(exact_labels.into_iter().next().expect("set has one item"));
    }
    if exact_labels.len() > 1 {
        return Err(ambiguous(kind, reference, &exact_labels));
    }
    let unique = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect::<BTreeSet<_>>();
    if unique.is_empty() {
        return Err(Error::InvalidInput(format!(
            "no {kind} matched {reference:?}; use an explicit {kind} reference"
        )));
    }
    Err(ambiguous(kind, reference, &unique))
}

fn ambiguous(kind: &str, reference: &str, ids: &BTreeSet<String>) -> Error {
    Error::InvalidInput(format!(
        "{kind} reference {reference:?} is ambiguous; candidates: {}",
        ids.iter().cloned().collect::<Vec<_>>().join(", ")
    ))
}

fn string_field<'a>(object: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| object.get(*key).and_then(Value::as_str))
}

fn visit_objects(value: &Value, visitor: &mut impl FnMut(&serde_json::Map<String, Value>)) {
    match value {
        Value::Object(object) => {
            visitor(object);
            for value in object.values() {
                visit_objects(value, visitor);
            }
        }
        Value::Array(values) => {
            for value in values {
                visit_objects(value, visitor);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{MemorySecretStore, SecretKind, SecretStore};
    use secrecy::SecretString;
    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        task::JoinHandle,
    };
    use url::Url;

    #[test]
    fn instrument_resolution_prefers_exact_names_and_ids() {
        let response = json!({"hits": [
            {"title": "Volvo B", "tickerSymbol": "VOLV-B", "orderBookId": "5247"},
            {"title": "Volvo A", "tickerSymbol": "VOLV-A", "orderBookId": "5246"}
        ]});
        assert_eq!(choose_orderbook("VOLV-B", &response).unwrap(), "5247");
        assert_eq!(choose_orderbook("5246", &response).unwrap(), "5246");
        assert!(choose_orderbook("Volvo", &response).is_err());
    }

    #[test]
    fn singleton_results_do_not_override_an_unmatched_reference() {
        let instrument = json!({"hits": [
            {"title": "Volvo B", "tickerSymbol": "VOLV-B", "orderBookId": "5247"}
        ]});
        assert!(choose_orderbook("typo", &instrument).is_err());

        let account = json!({"accounts": [{"name": "ISK", "accountId": "a"}]});
        assert!(choose_account("wrong", AccountField::AccountId, &account).is_err());
    }

    #[test]
    fn account_resolution_refuses_ambiguous_names() {
        let response = json!({"accounts": [
            {"name": "ISK", "accountId": "a"},
            {"name": "ISK", "accountId": "b"}
        ]});
        assert!(choose_account("ISK", AccountField::AccountId, &response).is_err());
        assert_eq!(
            choose_account("a", AccountField::AccountId, &response).unwrap(),
            "a"
        );
    }

    #[test]
    fn explicit_references_bypass_discovery() {
        assert_eq!(
            explicit_reference("orderbook:5247", "orderbook"),
            Some("5247")
        );
        assert_eq!(
            explicit_reference("account-url:abc", "account-url"),
            Some("abc")
        );
        assert_eq!(explicit_reference("account:abc", "account-url"), None);
    }

    #[test]
    fn task_context_rejects_an_operation_from_another_command() {
        let mut service = BrokerageService::new("test").unwrap();
        service.command = "stocks show";
        assert!(service.plan("getStock", no_input()).is_ok());
        assert!(service.plan("searchInstruments", no_input()).is_err());
        assert!(BrokerageService::plan_supporting_read("searchInstruments", no_input()).is_ok());
        assert!(service.plan("getCertificate", no_input()).is_err());
        assert!(BrokerageService::plan_supporting_read("getCertificate", no_input()).is_err());
    }

    #[cfg(feature = "write")]
    #[test]
    fn known_mutation_rejections_are_errors() {
        assert!(
            validate_mutation_result(
                "placeOrder",
                &json!({"orderRequestStatus": "ERROR", "message": "rejected"}),
            )
            .is_err()
        );
        assert!(
            validate_mutation_result("placeStopLossOrder", &json!({"status": "ERROR"})).is_err()
        );
        assert!(
            validate_mutation_result("modifyOrder", &json!({"orderRequestStatus": "SUCCESS"}))
                .is_ok()
        );
        assert!(validate_mutation_result("deleteOrder", &json!({})).is_err());
    }

    #[cfg(feature = "write")]
    #[test]
    fn savings_schedule_is_validated_before_execution() {
        let funds = vec!["fund-a=40".parse().unwrap(), "fund-b=60".parse().unwrap()];
        assert!(validate_savings_schedule(1, 2, &funds).is_ok());
        assert!(validate_savings_schedule(2, 2, &funds).is_err());

        let bad_total = vec!["fund-a=40".parse().unwrap(), "fund-b=50".parse().unwrap()];
        assert!(validate_savings_schedule(1, 2, &bad_total).is_err());

        let mut resolved = BTreeMap::new();
        insert_fund_distribution(&mut resolved, "41567".into(), 40).unwrap();
        assert!(insert_fund_distribution(&mut resolved, "41567".into(), 60).is_err());
    }

    #[cfg(feature = "write")]
    #[test]
    fn deletion_readback_proves_absence_or_fails_closed() {
        assert!(verify_absent(&json!([]), "gone", &["id"], &[]).is_ok());
        assert!(verify_absent(&json!([{"id": "gone"}]), "gone", &["id"], &[]).is_err());
        assert!(verify_absent(&json!({"messages": []}), "gone", &["id"], &[]).is_err());
        assert!(
            verify_absent(&json!([{"name": "unknown-id-shape"}]), "gone", &["id"], &[],).is_err()
        );
        assert!(
            verify_absent(
                &json!({"monthlySavings": []}),
                "gone",
                &["savingId"],
                &["monthlySavings"],
            )
            .is_ok()
        );
        assert!(
            verify_absent(
                &json!({"monthlySavings": [{"savingId": "other"}]}),
                "gone",
                &["savingId"],
                &["monthlySavings"],
            )
            .is_ok()
        );
        assert!(
            verify_absent(
                &json!({"monthlySavings": [{"name": "unknown-id-shape"}]}),
                "gone",
                &["savingId"],
                &["monthlySavings"],
            )
            .is_err()
        );
        assert!(verify_absent(&json!({"message": "ok"}), "gone", &["id"], &[]).is_err());
    }

    #[cfg(feature = "write")]
    #[test]
    fn watchlist_readback_proves_membership_or_fails_closed() {
        let current = json!([{
            "watchListId": "watchlist-1",
            "orderbookIds": ["41567", {"orderbookId": "5247"}]
        }]);
        assert!(verify_watchlist_membership(&current, "watchlist-1", "41567", true).is_ok());
        assert!(verify_watchlist_membership(&current, "watchlist-1", "other", false).is_ok());
        assert!(verify_watchlist_membership(&current, "watchlist-1", "missing", true).is_err());
        assert!(verify_watchlist_membership(&current, "watchlist-1", "41567", false).is_err());

        let legacy = json!([{"id": "watchlist-1", "orderbooks": ["41567"]}]);
        assert!(verify_watchlist_membership(&legacy, "watchlist-1", "41567", true).is_ok());
        assert!(verify_watchlist_membership(&json!([]), "watchlist-1", "41567", false).is_ok());

        for malformed in [
            json!({"watchLists": []}),
            json!(["watchlist-1"]),
            json!([{"name": "missing-id", "orderbookIds": []}]),
            json!([{"watchListId": "watchlist-1"}]),
            json!([{"watchListId": "watchlist-1", "orderbookIds": "41567"}]),
            json!([{"watchListId": "watchlist-1", "orderbookIds": [{"name": "unknown"}]}]),
            json!([
                {"watchListId": "watchlist-1", "orderbookIds": []},
                {"watchListId": "watchlist-1", "orderbookIds": []}
            ]),
        ] {
            assert!(verify_watchlist_membership(&malformed, "watchlist-1", "41567", true).is_err());
        }
    }

    #[test]
    fn output_preflight_never_replaces_an_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("note.pdf");
        std::fs::write(&destination, b"old").unwrap();
        assert!(prepare_output(&destination, false).is_err());
        let prepared = prepare_output(&destination, true).unwrap();
        drop(prepared);
        assert_eq!(std::fs::read(destination).unwrap(), b"old");
    }

    #[tokio::test]
    async fn error_responses_never_replace_the_stored_session() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nset-cookie: changed=yes; Path=/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });

        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("test".into(), store.clone()).unwrap();
        let mut authenticated =
            HttpSession::for_test(url::Url::parse(&format!("http://{address}")).unwrap()).unwrap();
        authenticated.set_session_metadata(Some(SecretString::from("security")), None, None, None);
        let mut service = BrokerageService {
            manager,
            public_session: HttpSession::empty().unwrap(),
            authenticated_session: Some(authenticated),
            command: "",
            output: TaskOutput::Buffer(Arc::new(Mutex::new(Vec::new()))),
        };
        assert!(
            run_task_with_service(&mut service, Task::Overview, false)
                .await
                .is_err()
        );
        assert!(store.get("test", SecretKind::Session).unwrap().is_none());
    }

    #[tokio::test]
    async fn semantic_cli_fixtures_cover_requests_output_downloads_and_streams() {
        let (origin, request) = fixture_server(
            "application/json",
            include_bytes!("../tests/fixtures/overview.json"),
        )
        .await;
        let (mut service, output) = fixture_service(origin, true);
        let task = crate::cli::task_from_args_for_test(["avanzarr", "overview"]);
        run_task_with_service(&mut service, task, false)
            .await
            .unwrap();
        let request = String::from_utf8(request.await.unwrap()).unwrap();
        assert!(
            request.starts_with("GET /_api/account-overview/overview/categorizedAccounts HTTP/1.1")
        );
        let human = captured_output(&output);
        assert!(human.contains("Long-term ISK"));
        assert!(human.contains("Available"));
        assert!(!human.contains("wireOnly"));

        let (origin, request) = fixture_server(
            "application/json",
            include_bytes!("../tests/fixtures/overview.json"),
        )
        .await;
        let (mut service, output) = fixture_service(origin, true);
        let task = crate::cli::task_from_args_for_test(["avanzarr", "overview"]);
        run_task_with_service(&mut service, task, true)
            .await
            .unwrap();
        let _ = request.await.unwrap();
        let envelope: Value = serde_json::from_str(&captured_output(&output)).unwrap();
        assert_eq!(envelope["schema_version"], 1);
        assert_eq!(envelope["kind"], "overview");
        assert_eq!(envelope["source"]["accounts"][0]["name"], "Long-term ISK");

        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("note.pdf");
        let destination_text = destination.to_string_lossy().into_owned();
        let (origin, request) = fixture_server(
            "application/pdf",
            include_bytes!("../tests/fixtures/response.bin"),
        )
        .await;
        let (mut service, output) = fixture_service(origin, true);
        let task = crate::cli::task_from_args_for_test([
            "avanzarr",
            "contract-notes",
            "download",
            "note-7",
            "--account",
            "account-url:a-1",
            "--output",
            &destination_text,
        ]);
        run_task_with_service(&mut service, task, false)
            .await
            .unwrap();
        let request = String::from_utf8(request.await.unwrap()).unwrap();
        assert!(
            request.starts_with("GET /_api/contract-notes/documents/a-1/note-7/note.pdf HTTP/1.1")
        );
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            include_bytes!("../tests/fixtures/response.bin")
        );
        assert!(captured_output(&output).contains("Contract note"));

        for json_output in [false, true] {
            let (origin, request) = fixture_server(
                "text/event-stream",
                include_bytes!("../tests/fixtures/response.sse"),
            )
            .await;
            let (mut service, output) = fixture_service(origin, true);
            let task = crate::cli::task_from_args_for_test([
                "avanzarr",
                "streams",
                "depth",
                "orderbook:5247",
            ]);
            run_task_with_service(&mut service, task, json_output)
                .await
                .unwrap();
            let request = String::from_utf8(request.await.unwrap()).unwrap();
            assert!(request.starts_with("GET /_push/order-depth-web-push/5247 HTTP/1.1"));
            let rendered = captured_output(&output);
            if json_output {
                let event: Value = serde_json::from_str(rendered.trim()).unwrap();
                assert_eq!(event["schema_version"], 1);
                assert_eq!(event["kind"], "order-depth-event");
                assert_eq!(event["source"]["data"]["value"], 123);
            } else {
                assert_eq!(rendered, "[price] {\"value\":123}\n");
            }
        }
    }

    #[cfg(feature = "write")]
    #[tokio::test]
    async fn watchlist_changes_require_a_matching_readback() {
        for (subcommand, readback, expected_present) in [
            (
                "add",
                br#"[{"watchListId":"watchlist-1","orderbookIds":["41567"]}]"#.as_slice(),
                true,
            ),
            (
                "remove",
                br#"[{"watchListId":"watchlist-1","orderbookIds":[]}]"#.as_slice(),
                false,
            ),
        ] {
            let (origin, requests) = fixture_sequence_server(vec![
                ("application/json", b""),
                ("application/json", readback),
            ])
            .await;
            let (mut service, output) = fixture_service(origin, true);
            let task = crate::cli::task_from_args_for_test([
                "avanzarr",
                "watchlists",
                subcommand,
                "watchlist-1",
                "instrument:41567",
            ]);
            run_task_with_service(&mut service, task, false)
                .await
                .unwrap();

            let requests = requests.await.unwrap();
            assert_eq!(requests.len(), 2);
            let mutation = String::from_utf8(requests[0].clone()).unwrap();
            assert!(mutation.starts_with(&format!(
                "POST /_api/watchlist/watchlist/{subcommand}/watchlist-1/41567 HTTP/1.1"
            )));
            let readback = String::from_utf8(requests[1].clone()).unwrap();
            assert!(readback.starts_with("GET /_api/watchlist/watchlist HTTP/1.1"));

            let rendered = captured_output(&output);
            assert!(rendered.contains("Watchlist result"));
            assert!(rendered.contains("Updated: yes"));
            let expected_present = if expected_present { "yes" } else { "no" };
            assert!(rendered.contains(&format!("Present: {expected_present}")));
        }

        let (origin, requests) = fixture_sequence_server(vec![
            ("application/json", b""),
            (
                "application/json",
                br#"[{"watchListId":"watchlist-1","orderbookIds":[]}]"#,
            ),
        ])
        .await;
        let (mut service, output) = fixture_service(origin, true);
        let task = crate::cli::task_from_args_for_test([
            "avanzarr",
            "watchlists",
            "add",
            "watchlist-1",
            "41567",
        ]);
        let error = run_task_with_service(&mut service, task, false)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("absent after the watchlist change")
        );
        assert!(captured_output(&output).is_empty());
        assert_eq!(requests.await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn contract_note_rejects_non_pdf_binary_before_publication() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("note.pdf");
        let destination_text = destination.to_string_lossy().into_owned();
        let (origin, request) = fixture_server(
            "application/octet-stream",
            include_bytes!("../tests/fixtures/response.bin"),
        )
        .await;
        let (mut service, _output) = fixture_service(origin, true);
        let task = crate::cli::task_from_args_for_test([
            "avanzarr",
            "contract-notes",
            "download",
            "note-7",
            "--account",
            "account-url:a-1",
            "--output",
            &destination_text,
        ]);
        let error = run_task_with_service(&mut service, task, false)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("application/pdf"));
        let _ = request.await.unwrap();
        assert!(!destination.exists());
    }

    fn fixture_service(
        origin: Url,
        authenticated: bool,
    ) -> (BrokerageService, Arc<Mutex<Vec<u8>>>) {
        let manager =
            AuthManager::new("fixture".into(), Arc::new(MemorySecretStore::default())).unwrap();
        let output = Arc::new(Mutex::new(Vec::new()));
        let (public_session, authenticated_session) = if authenticated {
            let mut session = HttpSession::for_test(origin).unwrap();
            session.set_session_metadata(
                Some(SecretString::from("fixture-security")),
                None,
                None,
                None,
            );
            (HttpSession::empty().unwrap(), Some(session))
        } else {
            (HttpSession::for_test(origin).unwrap(), None)
        };
        (
            BrokerageService {
                manager,
                public_session,
                authenticated_session,
                command: "",
                output: TaskOutput::Buffer(Arc::clone(&output)),
            },
            output,
        )
    }

    fn captured_output(output: &Arc<Mutex<Vec<u8>>>) -> String {
        String::from_utf8(
            output
                .lock()
                .expect("test output lock is not poisoned")
                .clone(),
        )
        .unwrap()
    }

    async fn fixture_server(
        content_type: &'static str,
        body: &'static [u8],
    ) -> (Url, JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0_u8; 16 * 1024];
            let length = stream.read(&mut request).await.unwrap();
            request.truncate(length);
            let headers = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(headers.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
            request
        });
        (Url::parse(&format!("http://{address}")).unwrap(), server)
    }

    #[cfg(feature = "write")]
    async fn fixture_sequence_server(
        responses: Vec<(&'static str, &'static [u8])>,
    ) -> (Url, JoinHandle<Vec<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut requests = Vec::with_capacity(responses.len());
            for (content_type, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = vec![0_u8; 16 * 1024];
                let length = stream.read(&mut request).await.unwrap();
                request.truncate(length);
                let headers = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(headers.as_bytes()).await.unwrap();
                stream.write_all(body).await.unwrap();
                requests.push(request);
            }
            requests
        });
        (Url::parse(&format!("http://{address}")).unwrap(), server)
    }
}
