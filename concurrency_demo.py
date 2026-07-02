#!/usr/bin/env python3
# -*- coding: utf-8 -*-

"""
KV 存储并发测试演示脚本
使用方法: python concurrency_demo.py
"""

import socket
import time
import threading
import random
from concurrent.futures import ThreadPoolExecutor

# ==================== RESP2 协议编码 ====================

def resp_encode_array(parts):
    """将命令列表编码为 RESP2 数组格式"""
    out = f"*{len(parts)}\r\n"
    for part in parts:
        out += f"${len(part)}\r\n{part}\r\n"
    return out.encode()

def resp_encode_bulk(data):
    """将数据编码为 RESP2 大字符串格式"""
    return f"${len(data)}\r\n{data}\r\n".encode()

# ==================== TCP 客户端 ====================

class KVClient:
    """简单的 TCP 客户端，连接 KV 存储"""
    
    def __init__(self, host='127.0.0.1', port=6379):
        self.host = host
        self.port = port
        self.sock = None
        
    def connect(self):
        """建立连接"""
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.settimeout(3)
        self.sock.connect((self.host, self.port))
        
    def close(self):
        """关闭连接"""
        if self.sock:
            self.sock.close()
            self.sock = None
            
    def send_command(self, *args):
        """发送命令并接收响应"""
        if not self.sock:
            self.connect()
            
        # 编码命令
        data = resp_encode_array(args)
        self.sock.sendall(data)
        
        # 接收响应（简单处理，只读第一块）
        response = self.sock.recv(4096)
        return response.decode().strip()
    
    def set(self, key, value):
        """SET 命令"""
        return self.send_command('SET', key, value)
    
    def get(self, key):
        """GET 命令"""
        return self.send_command('GET', key)
    
    def incr(self, key):
        """INCR 命令"""
        return self.send_command('INCR', key)
    
    def delete(self, key):
        """DEL 命令"""
        return self.send_command('DEL', key)

# ==================== 测试函数 ====================

def test_single_operation(client_id):
    """单个客户端执行一次读写"""
    client = KVClient()
    try:
        key = f"test:key_{client_id}"
        value = f"value_{client_id}_{int(time.time())}"
        
        # SET
        resp = client.set(key, value)
        if not resp.startswith('+OK'):
            print(f"❌ [Client {client_id}] SET 失败: {resp}")
            return False
            
        # GET
        resp = client.get(key)
        if '$-1' in resp:
            print(f"❌ [Client {client_id}] GET 失败: 键不存在")
            return False
            
        # DEL
        resp = client.delete(key)
        if not resp.startswith(':1'):
            print(f"❌ [Client {client_id}] DEL 失败: {resp}")
            return False
            
        print(f"✅ [Client {client_id}] 操作成功: SET → GET → DEL")
        return True
        
    except Exception as e:
        print(f"❌ [Client {client_id}] 异常: {e}")
        return False
    finally:
        client.close()

def test_concurrent_set(thread_id, count):
    """并发 SET 测试"""
    client = KVClient()
    try:
        success = 0
        for i in range(count):
            key = f"concurrent:set_{thread_id}_{i}"
            value = f"value_{i}"
            resp = client.set(key, value)
            if resp.startswith('+OK'):
                success += 1
        print(f"  📝 线程 {thread_id}: SET {success}/{count} 成功")
        return success
    except Exception as e:
        print(f"  ❌ 线程 {thread_id} 异常: {e}")
        return 0
    finally:
        client.close()

def test_atomic_incr(thread_id, count):
    """原子 INCR 测试（多个线程对同一个键自增）"""
    client = KVClient()
    key = "atomic:counter"
    try:
        for i in range(count):
            resp = client.incr(key)
            # 验证响应是整数
            if not resp.startswith(':'):
                print(f"  ⚠️ 线程 {thread_id}: INCR 响应异常: {resp}")
        print(f"  🔢 线程 {thread_id}: INCR {count} 次完成")
        return count
    except Exception as e:
        print(f"  ❌ 线程 {thread_id} 异常: {e}")
        return 0
    finally:
        client.close()

# ==================== 主测试函数 ====================

def run_concurrency_test():
    print("=" * 60)
    print("🔬 KV 存储并发测试演示")
    print("=" * 60)
    
    # 检查服务是否可用
    print("⏳ 检查服务状态...")
    try:
        test_client = KVClient()
        test_client.connect()
        test_client.set("ping", "pong")
        test_client.close()
        print("✅ 服务正常")
    except Exception as e:
        print(f"❌ 无法连接服务: {e}")
        print("💡 请先启动服务: cargo run")
        return
    
    print("=" * 60)
    print("🧪 测试 1: 多客户端并发读写 (100 个客户端, 每个 10 次操作)")
    print("-" * 60)
    
    start_time = time.time()
    with ThreadPoolExecutor(max_workers=20) as executor:
        futures = [executor.submit(test_single_operation, i) for i in range(100)]
        results = [f.result() for f in futures]
    
    elapsed = time.time() - start_time
    success_count = sum(1 for r in results if r)
    print(f"✅ 完成! 成功: {success_count}/100, 耗时: {elapsed:.2f}秒")
    
    print("=" * 60)
    print("🧪 测试 2: 并发 SET 写入 (50 个线程, 每个 50 次)")
    print("-" * 60)
    
    start_time = time.time()
    with ThreadPoolExecutor(max_workers=20) as executor:
        futures = [executor.submit(test_concurrent_set, i, 50) for i in range(50)]
        results = [f.result() for f in futures]
    
    elapsed = time.time() - start_time
    total_sets = sum(results)
    print(f"✅ 完成! SET 成功: {total_sets}/2500, 耗时: {elapsed:.2f}秒")
    
    print("=" * 60)
    print("🧪 测试 3: 原子 INCR 计数 (20 个线程, 每个 100 次)")
    print("-" * 60)
    
    # 重置计数器
    client = KVClient()
    client.set("atomic:counter", "0")
    client.close()
    
    start_time = time.time()
    with ThreadPoolExecutor(max_workers=20) as executor:
        futures = [executor.submit(test_atomic_incr, i, 100) for i in range(20)]
        results = [f.result() for f in futures]
    
    elapsed = time.time() - start_time
    
    # 验证最终值
    client = KVClient()
    final_value = client.get("atomic:counter")
    client.close()
    
    total_incrs = sum(results)
    print(f"✅ 完成! INCR 成功: {total_incrs}/2000")
    print(f"📊 最终计数器值: {final_value}")
    if final_value == f":{total_incrs}":
        print("🎯 原子性验证通过!")
    else:
        print(f"⚠️ 原子性可能存在问题: 期望 {total_incrs}, 实际 {final_value}")
    
    print("=" * 60)
    print("📈 性能统计")
    print(f"  总请求数: {100 + total_sets + total_incrs}")
    print(f"  总耗时: {elapsed:.2f}秒")
    print("=" * 60)
    print("🎉 并发测试演示完成!")
    print("=" * 60)

# ==================== 快速测试入口 ====================

def quick_test():
    """快速测试：单个客户端执行简单操作"""
    print("⚡ 快速测试: 单个客户端基本操作")
    print("-" * 40)
    
    client = KVClient()
    try:
        # SET
        print("1️⃣ SET key='hello' value='world'")
        resp = client.set("hello", "world")
        print(f"   响应: {resp}")
        
        # GET
        print("2️⃣ GET key='hello'")
        resp = client.get("hello")
        print(f"   响应: {resp}")
        
        # INCR
        print("3️⃣ INCR key='counter'")
        resp = client.incr("counter")
        print(f"   响应: {resp}")
        resp = client.incr("counter")
        print(f"   响应: {resp}")
        
        # DEL
        print("4️⃣ DEL key='hello'")
        resp = client.delete("hello")
        print(f"   响应: {resp}")
        
        # GET 验证删除
        print("5️⃣ GET key='hello' (验证删除)")
        resp = client.get("hello")
        print(f"   响应: {resp}")
        
    finally:
        client.close()

# ==================== 运行入口 ====================

if __name__ == "__main__":
    print("\n💡 请确保 KV 服务已启动: cargo run")
    print("💡 按 Ctrl+C 可以中断测试\n")
    
    # 运行完整并发测试
    run_concurrency_test()
    
    # 或运行快速测试（取消注释下一行）
    # quick_test()