#!/usr/bin/env python3
"""
完整的慢查询演示脚本
展示慢查询原理，并在服务器日志和 Web 界面中看到记录
"""
import socket
import time
import sys

class SlowQueryDemo:
    def __init__(self, host='localhost', port=6379):
        self.host = host
        self.port = port
        self.sock = None
        self.connected = False
    
    def connect(self):
        """建立连接"""
        try:
            self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            self.sock.connect((self.host, self.port))
            self.sock.settimeout(2)
            self.connected = True
            print("✓ 连接成功")
            return True
        except Exception as e:
            print(f"✗ 连接失败: {e}")
            return False
    
    def send_cmd(self, *args):
        """发送 RESP 命令"""
        parts = [f"*{len(args)}"]
        for arg in args:
            arg_str = str(arg)
            parts.append(f"${len(arg_str)}")
            parts.append(arg_str)
        cmd = "\r\n".join(parts) + "\r\n"
        
        try:
            self.sock.send(cmd.encode())
            # 等待响应
            time.sleep(0.005)
            response = self.sock.recv(4096).decode()
            return response
        except Exception as e:
            return f"-ERR {e}\r\n"
    
    def ping(self):
        """测试连接"""
        return self.send_cmd("PING")
    
    def set(self, key, value):
        """设置键值"""
        return self.send_cmd("SET", key, value)
    
    def get(self, key):
        """获取键值"""
        return self.send_cmd("GET", key)
    
    def close(self):
        """关闭连接"""
        if self.sock:
            self.sock.close()
            self.connected = False
    
    def run_batch_write(self, count, size_bytes):
        """批量写入测试"""
        print(f"\n📝 批量写入测试: {count} 次, 每次 {size_bytes} 字节")
        value = "X" * size_bytes
        total_time = 0
        slow_queries = 0
        
        for i in range(count):
            key = f"batch_key_{i}"
            start = time.perf_counter()
            resp = self.set(key, value)
            elapsed = (time.perf_counter() - start) * 1000
            
            total_time += elapsed
            if elapsed >= 10:  # 阈值 10ms
                slow_queries += 1
                print(f"  ⚠️ 慢查询 #{i+1}: SET {key} 耗时 {elapsed:.2f}ms")
            
            if (i + 1) % 20 == 0:
                print(f"  进度: {i+1}/{count}")
        
        avg_time = total_time / count
        print(f"\n📊 结果: 总耗时 {total_time:.2f}ms, 平均 {avg_time:.2f}ms, 慢查询次数 {slow_queries}")
        return slow_queries
    
    def run_batch_read(self, count):
        """批量读取测试"""
        print(f"\n📖 批量读取测试: {count} 次")
        total_time = 0
        slow_queries = 0
        
        for i in range(count):
            key = f"batch_key_{i}"
            start = time.perf_counter()
            resp = self.get(key)
            elapsed = (time.perf_counter() - start) * 1000
            
            total_time += elapsed
            if elapsed >= 10:
                slow_queries += 1
                print(f"  ⚠️ 慢查询: GET {key} 耗时 {elapsed:.2f}ms")
            
            if (i + 1) % 50 == 0:
                print(f"  进度: {i+1}/{count}")
        
        avg_time = total_time / count
        print(f"\n📊 结果: 总耗时 {total_time:.2f}ms, 平均 {avg_time:.2f}ms, 慢查询次数 {slow_queries}")
        return slow_queries
    
    def run_incr_test(self, count):
        """INCR 测试"""
        print(f"\n🔢 INCR 测试: {count} 次")
        total_time = 0
        
        for i in range(count):
            start = time.perf_counter()
            resp = self.send_cmd("INCR", "counter")
            elapsed = (time.perf_counter() - start) * 1000
            total_time += elapsed
        
        avg_time = total_time / count
        print(f"📊 结果: 总耗时 {total_time:.2f}ms, 平均 {avg_time:.2f}ms")

def main():
    print("\n" + "=" * 60)
    print("  🐌 慢查询原理演示")
    print("=" * 60)
    print("\n📌 原理说明:")
    print("   1. 服务器设置了慢查询阈值: 2ms")
    print("   2. 当命令执行时间超过阈值时，系统自动记录")
    print("   3. 慢查询日志可通过 Web 界面查看")
    print("=" * 60)
    
    demo = SlowQueryDemo()
    
    if not demo.connect():
        print("\n请先启动服务: cargo run")
        sys.exit(1)
    
    # 1. 测试连接
    print("\n[1] 测试连接")
    resp = demo.ping()
    print(f"    PING -> {resp.strip()}")
    
    # 2. 快速写入测试（小数据，容易触发慢查询）
    print("\n[2] 开始慢查询测试...")
    demo.run_batch_write(100, 500)   # 100次，每次500字节
    
    # 3. 批量读取测试
    demo.run_batch_read(100)
    
    # 4. INCR 测试
    demo.run_incr_test(50)
    
    # 5. 大数据写入测试
    print("\n[3] 大数据写入测试（触发慢查询）")
    print("    写入 1MB 数据...")
    large_value = "X" * (1024 * 1024)  # 1MB
    
    start = time.perf_counter()
    resp = demo.set("large_key", large_value)
    elapsed = (time.perf_counter() - start) * 1000
    
    if elapsed >= 10:
        print(f"    ⚠️ 触发慢查询! SET large_key 耗时 {elapsed:.2f}ms")
    else:
        print(f"    ℹ️ 未触发慢查询，耗时 {elapsed:.2f}ms")
    
    demo.close()
    
    print("\n" + "=" * 60)
    print("  ✅ 测试完成！")
    print("=" * 60)
    print("\n📊 查看慢查询日志:")
    print("   1. 打开浏览器: http://localhost:8080")
    print("   2. 登录 admin/admin123")
    print("   3. 点击左侧「慢查询」菜单")
    print("   4. 查看刚才触发的慢查询记录")
    print("\n💡 提示: 慢查询记录包含命令、耗时、客户端信息")
    print("=" * 60)

if __name__ == "__main__":
    main()