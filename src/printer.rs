//! Printer connection module
//! 
//! Handles connection to the POSNet printer via TCP or serial port.

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tracing::info;
use crate::protocol::ConnectionConfig;

/// Connection to the POSNet printer
pub enum PrinterConnection {
    /// TCP connection
    Tcp(TcpConnection),
    /// Serial connection using tokio-serial
    Serial(SerialConnection),
}

impl PrinterConnection {
    /// Connect to the printer based on the configuration
    pub async fn connect(config: &ConnectionConfig) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        match config {
            ConnectionConfig::Tcp { host, port, .. } => {
                info!("Connecting to printer at {}:{}", host, port);
                let stream = TcpStream::connect(format!("{}:{}", host, port)).await?;
                info!("Connected to printer via TCP");
                Ok(PrinterConnection::Tcp(TcpConnection { stream }))
            }
            ConnectionConfig::Serial { port, baud, .. } => {
                info!("Connecting to printer via serial port {} @ {} baud", port, baud);
                let connection = SerialConnection::connect(port, *baud).await?;
                Ok(PrinterConnection::Serial(connection))
            }
        }
    }

    /// Read a complete response from the printer
    pub async fn read_response(&mut self) -> Result<Vec<u8>, tokio::io::Error> {
        match self {
            PrinterConnection::Tcp(tc) => tc.read_response().await,
            PrinterConnection::Serial(sc) => sc.read_response().await,
        }
    }
}

/// TCP connection wrapper
pub struct TcpConnection {
    pub stream: TcpStream,
}

impl TcpConnection {
    /// Send data to the printer
    pub async fn write_all(&mut self, data: &[u8]) -> Result<(), tokio::io::Error> {
        use tokio::io::AsyncWriteExt;
        self.stream.write_all(data).await?;
        self.stream.flush().await?;
        Ok(())
    }

    /// Read data from the printer
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, tokio::io::Error> {
        use tokio::io::AsyncReadExt;
        self.stream.read(buf).await
    }

    /// Read a complete response (ends with ESC \)
    pub async fn read_response(&mut self) -> Result<Vec<u8>, tokio::io::Error> {
        use tokio::io::AsyncReadExt;
        let mut buffer = Vec::new();
        let mut temp_buf = [0u8; 1024];

        loop {
            let n = self.stream.read(&mut temp_buf).await?;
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
                    break;
                }
            }
        }

        Ok(buffer)
    }
}

/// Serial connection wrapper using tokio-serial
pub struct SerialConnection {
    port: tokio_serial::SerialStream,
}

impl SerialConnection {
    /// Connect to a serial port
    pub async fn connect(port: &str, baud: u32) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Create a SerialPortBuilder and configure it
        // tokio_serial re-exports mio_serial::new which is the same as serialport::new
        let builder = tokio_serial::new(port, baud)
            .timeout(std::time::Duration::from_secs(5));
        
        // Open the serial stream
        let serial = tokio_serial::SerialStream::open(&builder)?;
        
        info!("Serial port configured: {}", port);
        
        Ok(SerialConnection { port: serial })
    }

    /// Send data to the printer via serial
    pub async fn write_all(&mut self, data: &[u8]) -> Result<(), tokio::io::Error> {
        use tokio::io::AsyncWriteExt;
        self.port.write_all(data).await?;
        self.port.flush().await?;
        Ok(())
    }

    /// Read data from the printer via serial
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, tokio::io::Error> {
        use tokio::io::AsyncReadExt;
        self.port.read(buf).await
    }

    /// Read a complete response from serial
    pub async fn read_response(&mut self) -> Result<Vec<u8>, tokio::io::Error> {
        use tokio::io::AsyncReadExt;
        let mut buffer = Vec::new();
        let mut temp_buf = [0u8; 1024];

        loop {
            let n = self.port.read(&mut temp_buf).await?;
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
                    break;
                }
            }
        }

        Ok(buffer)
    }
}

/// AsyncRead implementation for PrinterConnection
impl AsyncRead for PrinterConnection {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match &mut *self {
            PrinterConnection::Tcp(tc) => {
                std::pin::Pin::new(&mut tc.stream).poll_read(cx, buf)
            }
            PrinterConnection::Serial(sc) => {
                std::pin::Pin::new(&mut sc.port).poll_read(cx, buf)
            }
        }
    }
}

/// AsyncWrite implementation for PrinterConnection
impl AsyncWrite for PrinterConnection {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<Result<usize, std::io::Error>> {
        match &mut *self {
            PrinterConnection::Tcp(tc) => {
                std::pin::Pin::new(&mut tc.stream).poll_write(cx, buf)
            }
            PrinterConnection::Serial(sc) => {
                std::pin::Pin::new(&mut sc.port).poll_write(cx, buf)
            }
        }
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        match &mut *self {
            PrinterConnection::Tcp(tc) => {
                std::pin::Pin::new(&mut tc.stream).poll_flush(cx)
            }
            PrinterConnection::Serial(sc) => {
                std::pin::Pin::new(&mut sc.port).poll_flush(cx)
            }
        }
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        match &mut *self {
            PrinterConnection::Tcp(tc) => {
                std::pin::Pin::new(&mut tc.stream).poll_shutdown(cx)
            }
            PrinterConnection::Serial(sc) => {
                std::pin::Pin::new(&mut sc.port).poll_shutdown(cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_format() {
        // Test that commands have proper format
        let cmd = crate::protocol::CommandBuilder::new("$f").unwrap().build();
        let bytes = cmd.to_bytes();
        
        // Should start with ESC P
        assert_eq!(bytes[0], 0x1B);
        assert_eq!(bytes[1], 0x50);
        
        // Should end with ESC \
        assert_eq!(bytes[bytes.len() - 2], 0x1B);
        assert_eq!(bytes[bytes.len() - 1], 0x5C);
    }
}

