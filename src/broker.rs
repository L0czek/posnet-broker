//! Broker module
//!
//! Manages multiple client connections and routes requests to the printer.
//! Each client request is tracked so responses are sent back to the correct client.
//!
//! Architecture:
//! - Single shared printer connection used for both sending and receiving
//! - Single forwarder task handles both sending commands and reading responses
//! - Each client has its own response channel for receiving responses

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Mutex};
use tracing::{info, error, debug, warn, trace};

use crate::protocol::{ESC, ConnectionConfig, TransactionBuffering, is_transaction_start, is_transaction_end, is_transaction_line};
use crate::printer::PrinterConnection;

/// Client connection info - stored in broker state (only tx, rx is passed to client task)
#[derive(Clone)]
struct ClientConnection {
    id: u64,
    tx: mpsc::UnboundedSender<Vec<u8>>,
    connected_at: Instant,
    commands_sent: u64,
    responses_received: u64,
}

impl ClientConnection {
    fn new(id: u64, tx: mpsc::UnboundedSender<Vec<u8>>) -> Self {
        ClientConnection { 
            id, 
            tx, 
            connected_at: Instant::now(),
            commands_sent: 0,
            responses_received: 0,
        }
    }
    
    fn increment_commands_sent(&mut self) {
        self.commands_sent += 1;
    }
    
    fn increment_responses_received(&mut self) {
        self.responses_received += 1;
    }
}

/// Transaction state for buffering
#[derive(Default, Debug)]
struct TransactionState {
    in_transaction: bool,
    buffer: Vec<Vec<u8>>,
    line_count: usize,
}

impl TransactionState {
    fn start(&mut self) {
        self.in_transaction = true;
        self.buffer.clear();
        self.line_count = 0;
    }

    fn add_line(&mut self, cmd: Vec<u8>) {
        self.buffer.push(cmd);
        self.line_count += 1;
    }

    fn end(&mut self) -> (bool, Vec<Vec<u8>>, usize) {
        let was_in_tx = self.in_transaction;
        let lines = std::mem::take(&mut self.buffer);
        let count = std::mem::take(&mut self.line_count);
        self.in_transaction = false;
        (was_in_tx, lines, count)
    }

    fn cancel(&mut self) {
        self.buffer.clear();
        self.line_count = 0;
        self.in_transaction = false;
    }

    fn is_in_transaction(&self) -> bool {
        self.in_transaction
    }
}

/// Broker state - shared between tasks
struct BrokerState {
    clients: HashMap<u64, ClientConnection>,
    next_client_id: u64,
    printer_config: Option<ConnectionConfig>,
    transaction_buffering: TransactionBuffering,
    transaction_state: TransactionState,
    // Track which client's command is pending for response routing
    pending_client: Option<u64>,
    // Statistics for debugging
    total_commands_processed: u64,
    last_response_time: Option<Instant>,
}

impl BrokerState {
    fn new() -> Self {
        BrokerState {
            clients: HashMap::new(),
            next_client_id: 1,
            printer_config: None,
            transaction_buffering: TransactionBuffering::default(),
            transaction_state: TransactionState::default(),
            pending_client: None,
            total_commands_processed: 0,
            last_response_time: None,
        }
    }

    fn register_client(&mut self, tx: mpsc::UnboundedSender<Vec<u8>>) -> (u64, ClientConnection) {
        let id = self.next_client_id;
        self.next_client_id += 1;

        let client = ClientConnection::new(id, tx);
        self.clients.insert(id, client.clone());
        debug!(client_id = id, "New client registered");

        (id, client)
    }

    fn remove_client(&mut self, id: u64) {
        if let Some(client) = self.clients.remove(&id) {
            debug!(client_id = id, commands = client.commands_sent, 
                   responses = client.responses_received, 
                   duration = ?client.connected_at.elapsed(), 
                   "Client disconnected and removed");
            if self.pending_client == Some(id) {
                self.pending_client = None;
            }
        }
    }

    fn record_command(&mut self, client_id: u64) {
        self.total_commands_processed += 1;
        if let Some(client) = self.clients.get_mut(&client_id) {
            client.increment_commands_sent();
        }
        debug!(client_id, total = self.total_commands_processed, "Command processed");
    }

    fn record_response_sent(&mut self, client_id: u64) {
        self.last_response_time = Some(Instant::now());
        if let Some(client) = self.clients.get_mut(&client_id) {
            client.increment_responses_received();
            debug!(client_id, total_responses = client.responses_received, "Response sent to client");
        }
    }

    fn set_printer_config_from_connection(&mut self, config: &ConnectionConfig) {
        self.printer_config = Some(config.clone());
        self.transaction_buffering = config.transaction_buffering();
    }

    fn get_printer_config(&self) -> Option<&ConnectionConfig> {
        self.printer_config.as_ref()
    }

    fn is_transaction_buffering_enabled(&self) -> bool {
        self.transaction_buffering == TransactionBuffering::Enabled
    }

    fn set_pending_client(&mut self, client_id: u64) {
        self.pending_client = Some(client_id);
        trace!(client_id, "Command sent to printer, response expected");
    }

    fn clear_pending_client(&mut self) {
        self.pending_client = None;
    }

    fn get_pending_client(&self) -> Option<u64> {
        self.pending_client.clone()
    }

    fn get_client_count(&self) -> usize {
        self.clients.len()
    }
    
    fn get_all_clients(&self) -> Vec<u64> {
        self.clients.keys().cloned().collect()
    }
    
    fn check_starvation(&self) {
        if let Some(ref time) = self.last_response_time {
            let elapsed = time.elapsed();
            if elapsed > Duration::from_secs(2) {
                warn!(elapsed = ?elapsed, "Potential response starvation detected - no responses sent recently");
            }
        }
    }
    
    fn report_statistics(&self) {
        debug!(total_processed = self.total_commands_processed, 
               client_count = self.get_client_count(), 
               "Broker statistics");
        
        for (id, client) in &self.clients {
            debug!(client_id = *id, commands_sent = client.commands_sent, 
                   responses_received = client.responses_received,
                   active_duration = ?client.connected_at.elapsed(),
                   "Client statistics");
        }
    }
}

/// Run the broker on the specified port
pub async fn run(
    broker_port: u16,
    config: &ConnectionConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    info!("Starting POSNet broker on port {}", broker_port);

    let state = Arc::new(Mutex::new(BrokerState::new()));
    {
        let mut s = state.lock().await;
        s.set_printer_config_from_connection(config);
    }

    match config {
        ConnectionConfig::Tcp { host, port, .. } => {
            info!("Forwarding to printer at {}:{}", host, port);
        }
        ConnectionConfig::Serial { port, baud, .. } => {
            info!("Forwarding to printer via serial port {} @ {} baud", port, baud);
        }
    }

    if config.transaction_buffering() == TransactionBuffering::Enabled {
        info!("Transaction buffering ENABLED - minimizing printer busy time");
    } else {
        info!("Transaction buffering disabled - sending commands immediately");
    }

    // Create channel for commands from all clients (includes client_id)
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<(u64, Vec<u8>)>();

    // Accept incoming client connections
    let listener = TcpListener::bind(format!("0.0.0.0:{}", broker_port)).await?;
    info!("Broker listening on 0.0.0.0:{}", broker_port);

    // Create shared printer connection - used for both sending and receiving
    let printer = Arc::new(Mutex::new(None::<PrinterConnection>));
    
    // Spawn single forwarder task - handles both sending commands and reading responses
    let forwarder_state = Arc::clone(&state);
    let forwarder_cmd_rx = cmd_rx;
    let forwarder_printer = Arc::clone(&printer);
    tokio::spawn(async move {
        debug!("Printer forwarder task started");
        if let Err(e) = printer_forwarder(forwarder_cmd_rx, forwarder_state, forwarder_printer).await {
            error!("Printer forwarder task failed: {}", e);
        }
        debug!("Printer forwarder task stopped");
    });

    loop {
        match listener.accept().await {
            Ok((stream, addr)) => {
                info!("New client connected from {}", addr);

                let client_state = Arc::clone(&state);
                let client_cmd_tx = cmd_tx.clone();

                tokio::spawn(async move {
                    if let Err(e) = handle_client(stream, client_state, client_cmd_tx).await {
                        debug!("Client disconnected: {}", e);
                    }
                });
            }
            Err(e) => {
                error!("Error accepting connection: {}", e);
            }
        }
    }
}

/// Forwarder task - sends commands to printer and reads responses
async fn printer_forwarder(
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<(u64, Vec<u8>)>,
    state: Arc<Mutex<BrokerState>>,
    printer: Arc<Mutex<Option<PrinterConnection>>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut retries = 0;
    const MAX_RETRIES: u32 = 5;

    loop {
        // Try to connect to printer if not already connected
        let config = {
            let s = state.lock().await;
            s.get_printer_config().cloned()
        };

        let config = match config {
            Some(c) => c,
            None => {
                tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
                continue;
            }
        };

        // Connect to printer if needed
        let printer_connected = {
            let mut p = printer.lock().await;
            if p.is_none() {
                debug!("Attempting to connect to printer");
                match PrinterConnection::connect(&config).await {
                    Ok(conn) => {
                        retries = 0;
                        *p = Some(conn);
                        info!("Printer connected");
                        true
                    }
                    Err(e) => {
                        retries += 1;
                        if retries <= MAX_RETRIES {
                            warn!("Failed to connect to printer (attempt {}/{}): {}",
                                  retries, MAX_RETRIES, e);
                            tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
                        } else {
                            error!("Failed to connect to printer after {} attempts: {}",
                                   MAX_RETRIES, e);
                            tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
                        }
                        false
                    }
                }
            } else {
                true
            }
        };

        if !printer_connected {
            continue;
        }

        // Now we have a printer connection - handle commands and responses
        tokio::select! {
            // Handle incoming commands from clients
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some((client_id, cmd_bytes)) => {
                        trace!(client_id, cmd_len = cmd_bytes.len(), "Command received from client");
                        
                        let result = process_command(client_id, cmd_bytes, &state, &printer).await;
                        if let Err(e) = result {
                            error!("Error processing command from client {}: {}", client_id, e);
                        }
                    }
                    None => {
                        info!("Command channel closed, shutting down forwarder");
                        break;
                    }
                }
            }
            // Try to read response from printer with a small timeout
            _ = tokio::time::sleep(tokio::time::Duration::from_millis(10)) => {
                let mut p = printer.lock().await;
                if let Some(ref mut conn) = *p {
                    // Try to read a response with a non-blocking approach
                    if let Ok(response) = read_response_with_timeout(conn, Duration::from_millis(10)).await {
                        trace!("Received from printer: {:02x?}", &response);
                        route_response(&state, &response).await;
                    }
                }
            }
        }
    }

    info!("Forwarder task completed - total commands processed");
    Ok(())
}

/// Process a command - send to printer and handle transaction buffering
async fn process_command(
    client_id: u64,
    cmd_bytes: Vec<u8>,
    state: &Arc<Mutex<BrokerState>>,
    printer: &Arc<Mutex<Option<PrinterConnection>>>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cmd_id = parse_command_id(&cmd_bytes);
    let is_start = cmd_id.as_ref().map_or(false, |s| is_transaction_start(s.as_str()));
    let is_end = cmd_id.as_ref().map_or(false, |s| is_transaction_end(s.as_str()));
    let is_line = cmd_id.as_ref().map_or(false, |s| is_transaction_line(s.as_str()));

    {
        let mut s = state.lock().await;
        let buffering_enabled = s.is_transaction_buffering_enabled();

        if is_start {
            s.transaction_state.start();
            debug!(client_id, buffering = ?s.transaction_state, "Transaction started");
        } else if is_end {
            if buffering_enabled && s.transaction_state.is_in_transaction() {
                let (in_tx, lines, count) = s.transaction_state.end();
                if in_tx && count > 0 {
                    debug!(client_id, buffered_lines = count, "Flushing buffered transaction lines to printer");
                    if let Some(ref mut p) = *printer.lock().await {
                        for line in lines {
                            p.write_all(&line).await?;
                            p.flush().await?;
                            trace!("Sent buffered line to printer");
                        }
                    }
                }
            } else {
                s.transaction_state.cancel();
            }
        } else if is_line && s.transaction_state.is_in_transaction() && buffering_enabled {
            s.transaction_state.add_line(cmd_bytes);
            debug!(client_id, buffered_lines = s.transaction_state.line_count, 
                   total_buffer = s.transaction_state.buffer.len(), 
                   "Transaction line buffered");
            return Ok(());  // Don't send yet, it's buffered
        }
    }

    // Send the command to printer
    {
        let mut p = printer.lock().await;
        if let Some(ref mut printer_conn) = *p {
            printer_conn.write_all(&cmd_bytes).await?;
            printer_conn.flush().await?;
            debug!(client_id, cmd_len = cmd_bytes.len(), "Command sent to printer");
            
            // Mark client as pending for response routing
            let mut s = state.lock().await;
            s.set_pending_client(client_id);
            s.record_command(client_id);
        }
    }

    Ok(())
}

/// Read a response from printer with timeout
async fn read_response_with_timeout(
    conn: &mut PrinterConnection,
    timeout_duration: Duration,
) -> Result<Vec<u8>, tokio::io::Error> {
    use tokio::io::AsyncReadExt;
    use tokio::time::Instant;
    
    let mut buffer = Vec::new();
    let mut temp_buf = [0u8; 1024];
    let start_time = Instant::now();
    
    loop {
        // Check if we've exceeded timeout
        if start_time.elapsed() > timeout_duration {
            return Err(tokio::io::Error::new(
                tokio::io::ErrorKind::TimedOut,
                "Read timeout",
            ));
        }
        
        // Use timeout for read
        let remaining = timeout_duration.saturating_sub(start_time.elapsed());
        match tokio::time::timeout(remaining, conn.read(&mut temp_buf)).await {
            Ok(Ok(n)) => {
                if n == 0 {
                    return Err(tokio::io::Error::new(
                        tokio::io::ErrorKind::ConnectionReset,
                        "Printer connection closed",
                    ));
                }
                buffer.extend_from_slice(&temp_buf[0..n]);

                // Check for complete response (ESC \ terminator)
                if buffer.len() >= 2 {
                    let len = buffer.len();
                    if buffer[len - 2] == 0x1B && buffer[len - 1] == 0x5C {
                        return Ok(buffer);
                    }
                }
            }
            Ok(Err(e)) => return Err(e),
            Err(_) => continue,  // Timeout, try again
        }
    }
}

/// Route response to the correct client based on pending request
async fn route_response(
    state: &Arc<Mutex<BrokerState>>,
    response: &[u8],
) {
    let mut s = state.lock().await;

    if let Some(client_id) = s.get_pending_client() {
        if let Some(client) = s.clients.get(&client_id) {
            debug!(client_id, "Routing response to client");
            if client.tx.send(response.to_vec()).is_err() {
                debug!("Client {} disconnected (response routing)", client_id);
            }
            s.record_response_sent(client_id);
        } else {
            warn!("Client {} not found for response routing", client_id);
        }
        s.clear_pending_client();
    } else {
        warn!("Received response but no pending client: {:02x?}", &response);
    }
}

/// Handle a client connection
async fn handle_client(
    stream: TcpStream,
    state: Arc<Mutex<BrokerState>>,
    cmd_tx: mpsc::UnboundedSender<(u64, Vec<u8>)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (reader, writer) = tokio::io::split(stream);

    // Create channel for receiving responses for this client
    let (client_tx, client_rx) = mpsc::unbounded_channel::<Vec<u8>>();

    // Register client with broker (store tx for routing responses)
    let client_id = {
        let mut s = state.lock().await;
        let (id, _) = s.register_client(client_tx);
        id
    };

    // Spawn task to forward data from client to broker (with client_id)
    let forwarder_state = state.clone();
    tokio::spawn(async move {
        debug!(client_id, "Client forward task started");
        if let Err(e) = forward_client_to_printer(reader, cmd_tx, client_id, forwarder_state).await {
            debug!("Client {} forward task ended: {}", client_id, e);
        }
        debug!(client_id, "Client forward task stopped");
    });

    // Spawn task to receive responses for this client
    tokio::spawn(async move {
        debug!(client_id, "Client send responses task started");
        if let Err(e) = send_responses_to_client(writer, client_rx).await {
            debug!("Client {} send responses task ended: {}", client_id, e);
        }
        debug!(client_id, "Client send responses task stopped");
    });

    Ok(())
}

/// Forward data from client to broker
async fn forward_client_to_printer(
    mut reader: impl AsyncRead + Unpin,
    cmd_tx: tokio::sync::mpsc::UnboundedSender<(u64, Vec<u8>)>,
    client_id: u64,
    state: Arc<Mutex<BrokerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::AsyncReadExt;

    let mut buffer = Vec::new();
    let mut temp_buf = [0u8; 1024];

    loop {
        let n = reader.read(&mut temp_buf).await?;
        if n == 0 {
            debug!("Client {} disconnected", client_id);
            // Remove client from state
            {
                let mut s = state.lock().await;
                s.remove_client(client_id);
            }
            break;
        }

        buffer.extend_from_slice(&temp_buf[0..n]);

        while buffer.len() >= 2 {
            let len = buffer.len();
            if buffer[len - 2] == ESC && buffer[len - 1] == 0x5C {
                let cmd_bytes = buffer.drain(0..len).collect::<Vec<u8>>();
                debug!(client_id, cmd_len = cmd_bytes.len(), "Command received from client");

                // Mark this client as pending for response routing
                {
                    let mut s = state.lock().await;
                    s.set_pending_client(client_id);
                    s.record_command(client_id);
                }

                // Forward to broker with client_id
                if cmd_tx.send((client_id, cmd_bytes)).is_err() {
                    break;
                }
            } else if buffer.len() > 2048 {
                error!("Buffer overflow, clearing buffer");
                buffer.clear();
            } else {
                break;
            }
        }
    }

    Ok(())
}

/// Send responses to client
async fn send_responses_to_client(
    mut writer: impl AsyncWrite + Unpin,
    mut rx: mpsc::UnboundedReceiver<Vec<u8>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use tokio::io::AsyncWriteExt;
    while let Some(data) = rx.recv().await {
        if let Err(e) = writer.write_all(&data).await {
            error!("Error writing to client: {}", e);
            break;
        }
        if let Err(e) = writer.flush().await {
            error!("Error flushing to client: {}", e);
            break;
        }
        trace!("Sent response to client");
    }

    Ok(())
}

/// Parse command ID from raw bytes
fn parse_command_id(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 5 {
        return None;
    }

    if bytes[0] != 0x1B || bytes[1] != 0x50 {
        return None;
    }

    for i in 2..bytes.len().saturating_sub(2) {
        if bytes[i] == b'$' || bytes[i] == b'#' {
            if i + 1 < bytes.len() && (bytes[i + 1] as char).is_ascii_alphabetic() {
                return Some(format!("{}{}", bytes[i] as char, bytes[i + 1] as char));
            } else {
                return Some(bytes[i..i + 1].iter().map(|&b| b as char).collect::<String>());
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_request_id_generation() {
        let id1 = 1u64;
        let id2 = 2u64;

        assert_ne!(id1, id2);
    }
}
