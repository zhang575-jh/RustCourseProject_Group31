#!/usr/bin/env python3
"""
Pub/Sub 发布订阅功能演示 - 修复版
使用独立连接：订阅者一个连接，发布者另一个连接
"""
import socket
import time
import threading
import sys

class PubSubClient:
    def __init__(self, name, host='localhost', port=6379):
        self.name = name
        self.host = host
        self.port = port
        self.sock = None
        self.running = False
    
    def connect(self):
        """建立连接"""
        try:
            self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            self.sock.connect((self.host, self.port))
            self.sock.settimeout(2)
            print(f"[{self.name}] ✓ 连接成功")
            return True
        except Exception as e:
            print(f"[{self.name}] ✗ 连接失败: {e}")
            return False
    
    def send_raw(self, data):
        """发送原始数据"""
        try:
            self.sock.send(data)
            return True
        except Exception as e:
            print(f"[{self.name}] 发送错误: {e}")
            return False
    
    def send_cmd(self, *args):
        """发送 RESP 命令"""
        parts = [f"*{len(args)}"]
        for arg in args:
            arg_str = str(arg)
            parts.append(f"${len(arg_str)}")
            parts.append(arg_str)
        cmd = "\r\n".join(parts) + "\r\n"
        return self.send_raw(cmd.encode())
    
    def subscribe(self, channel):
        """订阅频道"""
        self.send_cmd("SUBSCRIBE", channel)
        print(f"[{self.name}] 📡 订阅频道: {channel}")
    
    def publish(self, channel, message):
        """发布消息（需要独立连接）"""
        self.send_cmd("PUBLISH", channel, message)
        # 读取响应
        try:
            response = self.sock.recv(4096).decode()
            return response
        except Exception as e:
            return f"错误: {e}"
    
    def listen(self, callback=None):
        """监听消息"""
        self.running = True
        while self.running:
            try:
                data = self.sock.recv(4096)
                if data:
                    self._handle_message(data, callback)
            except socket.timeout:
                continue
            except Exception as e:
                if self.running:
                    print(f"[{self.name}] 监听错误: {e}")
                break
    
    def _handle_message(self, data, callback):
        """处理接收到的消息"""
        decoded = data.decode()
        # 解析 RESP 数组，提取频道和消息
        result = self._parse_subscribe_message(decoded)
        if result:
            msg_type, channel, message = result
            if msg_type == "message":
                print(f"\n📩 [{self.name}] 收到 [{channel}] 消息: {message}")
                if callback:
                    callback(self.name, channel, message)
    
    def _parse_subscribe_message(self, resp_str):
        """解析订阅消息"""
        lines = resp_str.strip().split('\r\n')
        if len(lines) < 3:
            return None
        
        # 格式: *3\r\n$7\r\nmessage\r\n$4\r\nnews\r\n$11\r\nHello World\r\n
        try:
            # 跳过第一行 (*3)
            idx = 1
            # 读取消息类型
            if idx < len(lines) and lines[idx].startswith('$'):
                msg_type_len = int(lines[idx][1:])
                idx += 1
                if idx < len(lines):
                    msg_type = lines[idx]
                    idx += 1
                    
                    # 读取频道
                    if idx < len(lines) and lines[idx].startswith('$'):
                        channel_len = int(lines[idx][1:])
                        idx += 1
                        if idx < len(lines):
                            channel = lines[idx]
                            idx += 1
                            
                            # 读取消息
                            if idx < len(lines) and lines[idx].startswith('$'):
                                msg_len = int(lines[idx][1:])
                                idx += 1
                                if idx < len(lines):
                                    message = lines[idx]
                                    return (msg_type, channel, message)
        except Exception as e:
            pass
        return None
    
    def close(self):
        self.running = False
        if self.sock:
            self.sock.close()
            print(f"[{self.name}] 连接已关闭")

def subscriber_worker(name, channel, message_queue):
    """订阅者工作函数 - 运行在独立线程"""
    client = PubSubClient(name)
    if not client.connect():
        return
    
    client.subscribe(channel)
    
    def on_message(client_name, ch, msg):
        message_queue.append((client_name, ch, msg, time.time()))
    
    client.listen(on_message)
    client.close()

def main():
    print("\n" + "=" * 60)
    print("  📡 Pub/Sub 发布订阅功能演示")
    print("=" * 60)
    print("\n原理:")
    print("   • 发布者和订阅者使用独立的 TCP 连接")
    print("   • 发布者发送消息到频道")
    print("   • 所有订阅该频道的客户端都会收到消息")
    print("=" * 60)
    
    message_queue = []
    
    # 1. 创建发布者（独立连接）
    print("\n[1] 创建发布者...")
    publisher = PubSubClient("发布者")
    if not publisher.connect():
        print("连接失败！请确保服务已启动: cargo run")
        sys.exit(1)
    
    # 2. 创建订阅者（使用独立线程和独立连接）
    print("\n[2] 创建订阅者...")
    
    # 定义订阅者配置
    subscribers_config = [
        ("新闻订阅者", "news"),
        ("体育订阅者", "sports"),
        ("科技订阅者", "tech"),
        ("全频道订阅者", "*"),  # 订阅所有频道
    ]
    
    threads = []
    for name, channel in subscribers_config:
        thread = threading.Thread(
            target=subscriber_worker,
            args=(name, channel, message_queue),
            daemon=True
        )
        thread.start()
        threads.append(thread)
        time.sleep(0.3)  # 等待订阅建立
    
    print("\n[3] 等待订阅建立...")
    time.sleep(1)
    
    # 3. 发布消息
    print("\n" + "=" * 60)
    print("  📤 开始发布消息")
    print("=" * 60)
    
    # 测试消息列表
    test_messages = [
        ("news", "📰 今日头条: Rust 2024 Edition 正式发布！"),
        ("sports", "⚽ 体育新闻: 世界杯决赛 3:2，阿根廷夺冠！"),
        ("tech", "💻 科技新闻: OpenAI 发布 GPT-5 预览版"),
        ("news", "📰 快讯: 新的异步框架发布"),
        ("sports", "🏀 NBA: 湖人队晋级季后赛"),
        ("tech", "🤖 AI 新突破: 机器人完成复杂任务"),
    ]
    
    for i, (channel, message) in enumerate(test_messages, 1):
        print(f"\n[发布 {i}] 发布到 '{channel}' 频道")
        print(f"   消息: {message}")
        
        response = publisher.publish(channel, message)
        print(f"   响应: {response.strip() if response else '(无响应)'}")
        
        time.sleep(1)  # 等待消息传递
    
    # 4. 统计收到的消息
    print("\n" + "=" * 60)
    print("  📊 演示统计")
    print("=" * 60)
    
    print(f"\n收到的消息总数: {len(message_queue)}")
    
    # 按订阅者分组统计
    stats = {}
    for msg in message_queue:
        name = msg[0]
        stats[name] = stats.get(name, 0) + 1
    
    print("\n各订阅者收到消息数:")
    for name, count in stats.items():
        print(f"   • {name}: {count} 条")
    
    print("\n消息传递记录:")
    for msg in message_queue[-10:]:  # 显示最后10条
        name, channel, message, timestamp = msg
        print(f"   [{name}] 收到 [{channel}]: {message[:50]}...")
    
    # 5. 清理
    publisher.close()
    
    print("\n" + "=" * 60)
    print("  ✅ Pub/Sub 演示完成！")
    print("=" * 60)
    
    print("\n💡 说明:")
    print("   • 每个订阅者使用独立的 TCP 连接")
    print("   • 发布者使用另一个独立的 TCP 连接")
    print("   • 消息只会发送给订阅了对应频道的客户端")
    print("\n💡 扩展测试:")
    print("   打开多个终端，分别运行: python pubsub_subscriber.py news")
    print("   然后运行: python pubsub_publisher.py news 'Hello'")

if __name__ == "__main__":
    main()