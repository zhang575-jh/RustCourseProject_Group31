# KV Store with Script Triggers
A high-concurrency in-memory key-value database built with Rust + Tokio, compatible with the Redis RESP2 protocol, with a Web management dashboard and a Rhai script trigger engine.

## Project Overview
This project implements a fully-featured in-memory key-value store with the following core capabilities:

TCP Service: Redis-compatible RESP2 protocol with 13+ commands

Storage Engine: Concurrent DashMap-based storage with TTL expiration

Persistence: WAL (Write-Ahead Log) + JSON snapshots for crash recovery

Script Triggers: Rhai-based event-driven scripting engine with 4 event types

Web Dashboard: Full-featured management UI with authentication and RBAC

Observability: Slow query logs, audit trails, and trigger execution logs

## Project Structure

kv/
├── src/
│   ├── main.rs                  # Entry point
│   ├── common/                  # Constants and error types
│   │   └── mod.rs
│   ├── protocol/                # RESP2 protocol layer
│   │   ├── frame.rs             # Frame types and serialization
│   │   └── parser.rs            # Streaming protocol parser
│   ├── storage/                 # Storage engine
│   │   ├── mod.rs               # KvStore trait
│   │   ├── mock_store.rs        # In-memory store (HashMap + TTL)
│   │   ├── wal.rs               # Write-Ahead Log
│   │   └── snapshot.rs          # JSON snapshot manager
│   ├── tcp/                     # TCP service layer
│   │   ├── command.rs           # Command parsing and execution
│   │   ├── connection.rs        # Connection wrapper
│   │   ├── handler.rs           # Connection lifecycle driver
│   │   ├── listener.rs          # TCP server (accept loop)
│   │   ├── manager.rs           # Connection pool (DashMap, max 1000)
│   │   └── pubsub.rs            # Pub/Sub (tokio broadcast)
│   ├── script/                  # Script trigger engine
│   │   ├── mod.rs               # TriggerEngine: register / dispatch / execute
│   │   └── trigger.rs           # Trigger, KvEvent, TriggerLog types
│   └── web/                     # Web management backend
│       ├── server.rs            # Axum server and AppState
│       ├── routes.rs            # REST API handlers
│       ├── auth.rs              # JWT + Argon2 authentication
│       └── middleware.rs        # Logging, rate-limit, audit, slow-query middleware
├── static/                      # Frontend static files
│   ├── index.html               # Single-page management UI
│   ├── style.css                # Styling
│   ├── app.js                   # Frontend logic
│   └── slow_test.html           # Slow query testing tool
├── data/                        # Persistence data directory
│   ├── wal.log
│   └── snapshots/
└── Cargo.toml                   # Project dependencies

## Quick Start

### Clone and build
cd /path/to/kv
cargo build --release

### Run the server
cargo run

The server will start two services:

TCP KV Service: localhost:6379 (Redis-compatible)

Web Dashboard: http://localhost:8080

## Default Accounts
Username	Password	Role
admin	admin123	Administrator (full access)
viewer	viewer123	Read-only (view only)

## Member 1: Network Layer & Protocol
Modules: src/protocol/, src/tcp/

RESP2 Protocol
Full Redis RESP2 implementation supporting all five frame types:

SimpleString (+)

Error (-)

Integer (:)

BulkString ($)

Array (*)

RespParser uses a BytesMut buffer for streaming parsing across TCP packet boundaries, handling both partial frames and pipelined commands.

Supported Commands
Category	Commands
Connection	PING, ECHO
Key-Value	GET, SET [EX/PX], DEL, EXISTS
Expiry	EXPIRE, TTL, PERSIST
Counter	INCR, INCRBY, DECR, DECRBY
Pub/Sub	PUBLISH, SUBSCRIBE, UNSUBSCRIBE
Server	INFO, DBSIZE, FLUSHALL
Connection Management
Max connections: 1000 (configurable)

Idle timeout: 300 seconds

Slow query threshold: 2ms (configurable)

Each connection runs in its own Tokio task

Connection manager tracks command counts and last command per connection

Test with redis-cli

### Basic commands
redis-cli -p 6379 PING
redis-cli -p 6379 SET hello world
redis-cli -p 6379 GET hello
redis-cli -p 6379 INCR counter
redis-cli -p 6379 INCRBY counter 5

### Expiry
redis-cli -p 6379 SET tmp value EX 60
redis-cli -p 6379 TTL tmp

### Pub/Sub (in separate terminals)
redis-cli -p 6379 SUBSCRIBE news
redis-cli -p 6379 PUBLISH news "Hello subscribers"

### Batch operations
redis-cli -p 6379 DEL key1 key2 key3
redis-cli -p 6379 EXISTS key1 key2

## Member 2: Storage Engine & Persistence
Modules: src/storage/

In-Memory Store
HashMap<String, Entry> protected by parking_lot::RwLock

Each entry stores:

value: Vec<u8> - Raw data

expire_at: Option<Instant> - Expiration timestamp

access_count: AtomicUsize - Access frequency tracking

TTL Expiration Strategy
Dual expiration mechanism:

Lazy Deletion: Check expiration on every get/exists/ttl access

Active Eviction: Background task samples 20 keys per second:

If expiry rate ≥ 25%, continue sampling (up to 16 rounds)

Prevents expired keys from accumulating

Redis-inspired random sampling algorithm

Write-Ahead Log (WAL)
Every write operation is synchronously appended to data/wal.log:

SET|key|hex_value|EX|secs
DEL|key
EXPIRE|key|secs
FLUSHALL
Text-based format for readability

Hex encoding for binary values

Automatic recovery on startup

Snapshots
JSON format with version, timestamp, key-value pairs, and remaining TTL

Auto-snapshot every 60 seconds

Keeps last 5 snapshots (configurable)

Crash recovery: load latest snapshot → replay WAL

Test Persistence

### Write data
redis-cli -p 6379 SET persist_test hello
redis-cli -p 6379 SET ttl_test world EX 60

### Restart the server
### (Ctrl+C, then cargo run again)

### Verify data survived
redis-cli -p 6379 GET persist_test
### Returns: "hello"
redis-cli -p 6379 TTL ttl_test
### Returns: remaining seconds

## Member 3: Script Trigger Engine
Modules: src/script/

Core Concept
The trigger engine embeds the Rhai scripting language to enable event-driven automation. When data changes, user-defined scripts execute automatically in response.

Event Types
Event	Fires When	Available Variables
on_set	SET command succeeds	key, value, event_type
on_delete	DEL/FLUSHALL succeeds	key, event_type
on_expire	EXPIRE command succeeds	key, secs, event_type
on_connect	New TCP client connects	peer, event_type
Script Execution Model
Event Bus: Storage operations publish events via MPSC channel

Async Execution: Scripts run in blocking thread pool (fire-and-forget)

Timeout Protection: Each script has configurable timeout (default 5s)

Sandboxing: Multiple safety limits applied:

Max operations: 100,000

Max expression depth: 50

Max string size: 65,536 bytes

Max array/map size: 1,000 elements

Script Example

// Alert when stock drops below 10
let qty = parse_int(value);
if qty < 10 {
    log("LOW STOCK: " + key + " = " + value);
    print("Alert triggered for " + key);
}

// Log all deletions
if event_type == "on_delete" {
    log("Deleted key: " + key);
}
Available Functions in Scripts
Function	Description
log(msg)	Output to trigger execution log
print(msg)	Output to trigger execution log
parse_int(s)	Parse string to integer (returns 0 on failure)
parse_float(s)	Parse string to float (returns 0.0 on failure)
key	Built-in variable: event key
value	Built-in variable: event value
event_type	Built-in variable: event type name

Trigger Management API

GET    /api/triggers              - List all triggers
POST   /api/triggers              - Create/delete trigger
POST   /api/triggers/{id}/toggle  - Enable/disable trigger
GET    /api/trigger-logs          - Get execution logs

Trigger JSON Structure

{
  "id": "uuid",
  "name": "Low Stock Alert",
  "event_type": "on_set",
  "key_pattern": "stock:*",
  "script": "let qty = parse_int(value); if qty < 10 { log('LOW: ' + key); }",
  "enabled": true,
  "created_at": 1712345678
}

Test Triggers

### 1. Create a trigger via Web UI or API
### 2. Execute matching operations
redis-cli -p 6379 SET stock:apple 5
redis-cli -p 6379 SET stock:banana 20
### 3. View execution logs in Web dashboard
### Expected: "LOW: stock:apple" appears in logs

## Member 4: Web Dashboard & Security
Modules: src/web/

REST API Endpoints
Endpoint	Method	Description
/api/login	POST	User authentication
/api/stats	GET	System statistics
/api/keys	GET	List all keys
/api/key/{key}	GET	Get specific key
/api/key	POST	Add/edit/delete key
/api/connections	GET	List active connections
/api/triggers	GET/POST	Manage triggers
/api/triggers/{id}/toggle	POST	Toggle trigger
/api/trigger-logs	GET	Trigger execution logs
/api/slowlog	GET	Slow query logs
/api/audit	GET	Audit logs
/api/config	GET/PUT/PATCH	System configuration
/api/users	GET/POST	User management
/api/users/{username}	GET	Get user
/api/users/{username}/password	PUT	Change password
/api/users/manage	POST	Delete/update user

Security Features
JWT Authentication: JSON Web Tokens for stateless authentication

Argon2 Password Hashing: Industry-standard password hashing

RBAC: Three roles with different permissions:

admin: Full access to all operations

user: Read/write access to keys, no user/trigger management

readonly: View-only access

Token Bucket Rate Limiting: Per-IP rate limiting with configurable capacity and refill rate

Audit Logging: All write operations and logins recorded

Web UI Pages
Page	Description
Dashboard	Real-time system stats (key count, connections, memory, channels)
Key Management	Browse, search, add, edit, delete key-value pairs
Trigger Management	Create, edit, enable/disable, delete Rhai triggers
Connection Monitor	View active connections with command stats
Slow Query Log	Review commands exceeding threshold
Audit Log	Track all user actions
User Management	Create, delete, update user roles (admin only)
System Configuration	Dynamic configuration editing (admin only)

Dynamic Configuration
The following settings can be changed at runtime via Web UI:

Setting	Description
max_connections	Maximum concurrent connections
rate_limit_enabled	Enable/disable rate limiting
rate_limit_capacity	Token bucket capacity
rate_limit_refill_rate	Tokens per second
log_level	Logging verbosity (error/warn/info/debug/trace)
slow_query_threshold_ms	Milliseconds before a query is considered slow
trigger_timeout_secs	Script execution timeout

## Slow Query Testing Tool
The project includes a dedicated testing tool at http://localhost:8080/slow_test.html (requires login):

Features
Data Size Testing: Small (100 ops), Medium (50 ops), Large (10 ops)

Custom Testing: Configurable operation count and data size

Batch Reads: 200 random read operations

Real-time Progress: Progress bar and live log output

Statistics Display: Current threshold, slow query count, key count

Visual Feedback: Color-coded log entries (success/info/warning/error)

Purpose
Verify slow query detection and logging

Test system performance under different load conditions

Demonstrate observability features

Performance benchmarking and tuning

## Tech Stack

Component	Library	Version
Async runtime	tokio	1.x
Web framework	axum	0.7
Script engine	rhai	1.x
Concurrent map	dashmap	5.x
JWT	jsonwebtoken	9.x
Password hash	argon2	0.5
Serialization	serde / serde_json	1.x
Logging	tracing	0.1
UUID	uuid	1.x
Byte handling	bytes	1.x
Error handling	thiserror	1.x
Concurrent primitives	parking_lot	0.12

## Architecture Diagram

┌─────────────────────────────────────────────────────────────┐
│                       Client Layer                          │
├─────────────────────────────────────────────────────────────┤
│  redis-cli  │  TCP Clients  │  Web Browser  │  API Clients  │
└─────────────┴───────────────┴───────────────┴────────────── ┘
                           │
        ┌──────────────────┴──────────────────┐
        │                                     │
        ▼                                     ▼
┌───────────────────┐                ┌─────────────────────┐
│   TCP Service     │                │   Web Service       │
│   (Tokio)         │                │   (Axum)            │
├───────────────────┤                ├─────────────────────┤
│ RESP2 Parser      │                │ JWT Auth            │
│ Command Handler   │                │ RBAC                │
│ Connection Mgr    │                │ Rate Limiter        │
│ Pub/Sub           │                │ Slow Query          │
└─────────┬─────────┘                │ Audit Log           │
          │                          └──────────┬──────────┘
          │                                     │
          └────────────┬────────────────────────┘
                       │
                       ▼
        ┌─────────────────────────────┐
        │      Trigger Engine         │
        │      (Rhai + Event Bus)     │
        ├─────────────────────────────┤
        │  Event Dispatch             │
        │  Script Execution           │
        │  Sandboxing                 │
        │  Log Collection             │
        └─────────────┬───────────────┘
                      │
                      ▼
        ┌─────────────────────────────┐
        │      Storage Engine         │
        │     (DashMap + Persistence) │
        ├─────────────────────────────┤
        │  Memory Store               │
        │  TTL Expiry                 │
        │  WAL Logging                │
        │  Snapshots                  │
        └─────────────────────────────┘

## Development and Testing

### Running Tests

### Run all tests
cargo test

### Run specific module tests
cargo test --test tcp_tests
cargo test --test storage_tests
cargo test --test script_tests
Manual Testing Flow
Start Server:

cargo run
TCP Testing (use redis-cli):

redis-cli -p 6379
Web UI Testing:

Open http://localhost:8080

Login with admin/admin123

Explore all features

Slow Query Testing:

Login to Web UI

Navigate to http://localhost:8080/slow_test.html

Run different test scenarios

Persistence Testing:

Write data

Restart server

Verify data persistence

Trigger Testing:

Create trigger via Web UI

Execute matching operations via redis-cli

Check trigger logs

## Performance Characteristics
Concurrency: DashMap enables lock-free concurrent reads

Throughput: Thousands of commands per second (dependent on data size)

Memory Efficiency: Per-entry atomic access counting

Persistence Overhead: WAL append-only (O(1) per write)

Snapshot Impact: Background thread, non-blocking

Script Execution: Parallel thread pool, isolated from main storage

## Known Limitations and Future Work
Current Limitations
Scripts are read-only (cannot modify storage)

No clustering or replication

Snapshot format is JSON (not optimized for large datasets)

Web frontend is vanilla JavaScript (no framework)

No TLS support for TCP connections

Potential Enhancements
Script Enhancements: Allow scripts to write to storage via kv_set function

Binary Serialization: Replace JSON with bincode or MessagePack for snapshots

Frontend Upgrade: Migrate to React/Vue for better UX

Distributed Features: Master-slave replication, data sharding

Connection Security: TLS/SSL support for TCP and Web services

Performance Optimizations: Batch WAL commits, delta snapshots

Monitoring Integration: Prometheus metrics, Grafana dashboards

## Project Contributors
Member	Role	Main Contributions
邬昊彤 (Project Lead)	Storage Engine	DashMap store, TTL expiry, WAL, snapshots, project coordination
张家赫	Script Trigger Engine	Rhai integration, event bus, sandboxing, trigger management
陈威扬	Web Dashboard & Security	Axum REST API, JWT auth, RBAC, rate limiting, frontend UI
董贤泽	TCP Service	Tokio server, RESP2 parser, connection handling, Pub/Sub

## License
This project is developed as part of the Rust Language Programming course at Xi'an Jiaotong University. For educational purposes only.