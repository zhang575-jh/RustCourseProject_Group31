#!/usr/bin/env python3
"""安全的慢查询演示脚本 - 使用小数据 + 大量循环"""
import socket
import time
import struct

class KVClient:
    def __init__(self, host='localhost', port=6379):
        self.host = host
        self.port = port
        self.sock = None
    
    def connect(self):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.connect((self.host, self.port))
        self.sock.settimeout(5)  # 设置超时
        return self
    
    def _send_recv(self, data):
        """发送数据并接收响应"""
        self.sock.send(data)
        # 逐步接收响应
        response = b''
        while True:
            try:
                chunk = self.sock.recv(4096)
                if not chunk:
                    break
                response += chunk
                # 简单判断是否接收完整（以 \r\n 结尾）
                if response.endswith(b'\r\n'):
                    break
            except socket.timeout:
                break
        return response.decode()
    
    def _cmd(self, *args):
        """构建 RESP 命令"""
        parts = [f"*{len(args)}"]
        for arg in args:
            arg_str = str(arg)
            parts.append(f"${len(arg_str)}")
            parts.append(arg_str)
        cmd = "\r\n".join(parts) + "\r\n"
        return self._send_recv(cmd.encode())
    
    def set(self, key, value):
        return self._cmd("SET", key, value)
    
    def get(self, key):
        return self._cmd("GET", key)
    
    def incr(self, key):
        return self._cmd("INCR", key)
    
    def delete(self, key):
        return self._cmd("DEL", key)
    
    def close(self):
        if self.sock:
            self.sock.close()

def main():
    print("\n" + "=" * 60)
    print("  慢查询功能演示（安全版）")
    print("=" * 60)
    
    try:
        client = KVClient().connect()
        print("✓ 连接成功\n")
        
        # 1. 正常操作
        print("[1] 正常操作")
        start = time.time()
        client.set("test_key", "hello")
        elapsed = (time.time() - start) * 1000
        print(f"    SET 耗时: {elapsed:.2f}ms")
        
        # 2. 大量循环写入（累积触发慢查询）
        print("\n[2] 批量写入 500 次（每次 1KB 数据）")
        batch_size = 500
        start = time.time()
        
        for i in range(batch_size):
            # 每个值约 1KB
            value = "x" * 1000
            client.set(f"batch_key_{i}", value)
        
        elapsed = (time.time() - start) * 1000
        print(f"    写入 {batch_size} 个键")
        print(f"    总耗时: {elapsed:.2f}ms")
        print(f"    平均每次: {elapsed/batch_size:.2f}ms")
        
        if elapsed >= 100:
            print(f"    ✅ 触发慢查询检测！")
        
        # 3. 大量循环读取
        print("\n[3] 批量读取 500 次")
        start = time.time()
        
        for i in range(batch_size):
            client.get(f"batch_key_{i}")
        
        elapsed = (time.time() - start) * 1000
        print(f"    读取 {batch_size} 个键")
        print(f"    总耗时: {elapsed:.2f}ms")
        
        # 4. INCR 循环
        print("\n[4] INCR 循环 200 次")
        start = time.time()
        
        for i in range(200):
            client.incr("counter")
        
        elapsed = (time.time() - start) * 1000
        print(f"    200 次 INCR 总耗时: {elapsed:.2f}ms")
        
        # 5. 混合操作
        print("\n[5] 混合操作 300 次")
        start = time.time()
        
        for i in range(100):
            client.set(f"mixed_{i}", str(i))
        for i in range(100):
            client.get(f"mixed_{i}")
        for i in range(100):
            client.delete(f"mixed_{i}")
        
        elapsed = (time.time() - start) * 1000
        print(f"    300 次混合操作总耗时: {elapsed:.2f}ms")
        
        client.close()
        
        print("\n" + "=" * 60)
        print("  ✅ 演示完成！")
        print("=" * 60)
        print("\n📊 查看慢查询日志:")
        print("   1. 浏览器打开 http://localhost:8080")
        print("   2. 登录 admin/admin123")
        print("   3. 点击左侧「慢查询」菜单")
        print("   4. 查看刚才触发的慢查询记录")
        
    except ConnectionRefusedError:
        print("\n❌ 连接失败！请先启动服务: cargo run")
    except Exception as e:
        print(f"\n❌ 错误: {e}")
        import traceback
        traceback.print_exc()

if __name__ == "__main__":
    main()