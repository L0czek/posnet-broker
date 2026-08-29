#!/usr/bin/env python3
"""
Example TCP client to test the POSNet broker.

This script demonstrates how to connect to the POSNet broker and send commands.
"""

import socket
import sys
import time

# POSNet protocol constants
ESC = b'\x1B'
CR = b'\x0D'

def calculate_checksum(data: bytes) -> str:
    """Calculate POSNet checksum (XOR of all bytes starting from position 2)."""
    check = 255
    # Skip first 2 bytes (ESC P)
    for byte in data[2:]:
        check ^= byte
    return f"{check:02X}"

def build_command(cmd_id: str, data: bytes = b"") -> bytes:
    """Build a POSNet command."""
    # Command format: ESC P [params] cmd_id [data] checksum ESC \
    # For simple commands, params can be empty
    command_body = cmd_id.encode() + data
    checksum = calculate_checksum(ESC + b'P' + command_body)
    
    return ESC + b'P' + command_body + checksum.encode() + ESC + b'\\'

def build_command_with_params(params: list, cmd_id: str, data: bytes = b"") -> bytes:
    """Build a POSNet command with numeric parameters."""
    param_str = ";".join(str(p) for p in params).encode()
    command_body = param_str + b" " + cmd_id.encode() + data
    checksum = calculate_checksum(ESC + b'P' + command_body)
    
    return ESC + b'P' + command_body + checksum.encode() + ESC + b'\\'

def send_status_request(sock: socket.socket) -> bytes:
    """Send ENQ to request status."""
    sock.sendall(b'\x05')  # ENQ
    return sock.recv(1)

def send_dle_request(sock: socket.socket) -> bytes:
    """Send DLE to request status (always available)."""
    sock.sendall(b'\x10')  # DLE
    return sock.recv(1)

def main():
    host = "localhost"
    port = 9000
    
    if len(sys.argv) > 1:
        host = sys.argv[1]
    if len(sys.argv) > 2:
        port = int(sys.argv[2])
    
    print(f"Connecting to POSNet broker at {host}:{port}")
    
    try:
        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        sock.settimeout(5.0)
        sock.connect((host, port))
        print("Connected!")
        
        # Request status using ENQ
        print("\n1. Sending ENQ to request status...")
        status = send_status_request(sock)
        print(f"   Status byte: 0x{status[0]:02X} ({bin(status[0])})")
        time.sleep(0.5)
        
        # Request status using DLE
        print("\n2. Sending DLE to request status...")
        status = send_dle_request(sock)
        print(f"   Status byte: 0x{status[0]:02X} ({bin(status[0])})")
        time.sleep(0.5)
        
        # Example: Query fiscal memory status
        print("\n3. Querying fiscal memory status (#s)...")
        cmd = build_command("#s")
        print(f"   Command bytes: {cmd.hex(' ')}")
        sock.sendall(cmd)
        response = sock.recv(1024)
        print(f"   Response: {response.hex(' ')}")
        print(f"   Response (raw): {response}")
        time.sleep(0.5)
        
        # Example: Query printer identification
        print("\n4. Querying printer identification (#v)...")
        cmd = build_command("#v")
        print(f"   Command bytes: {cmd.hex(' ')}")
        sock.sendall(cmd)
        response = sock.recv(1024)
        print(f"   Response: {response.hex(' ')}")
        print(f"   Response (raw): {response}")
        
        sock.close()
        print("\nDone!")
        
    except socket.timeout:
        print("Connection timed out!")
    except ConnectionRefusedError:
        print("Connection refused - is the broker running?")
    except Exception as e:
        print(f"Error: {e}")
        import traceback
        traceback.print_exc()

if __name__ == "__main__":
    main()
