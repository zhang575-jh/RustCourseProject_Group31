#!/usr/bin/env python3
"""
独立的订阅者脚本 - 可在多个终端运行
用法: python pubsub_subscriber.py [频道名]
"""
import socket
import sys
import time

class Subscriber:
    def __init__(self, channel, host='localhost', port=6379):
        self.channel = channel
        self.host = host
        self.port = port
        self.sock = None
    
    def connect(self):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.connect((self.host, self.port))
        print(f"✓ 连接到服务器")
        return True
    
    def subscribe(self):
        # 发送 SUBSCRIBE 命令
        cmd = f"*2\r\n$9\r\nSUBSCRIBE\r\n${len(self.channel)}\r\n{self.channel}\r\n"
        self.sock.send(cmd.encode())
        print(f"📡 订阅频道: {self.channel}")
        print("等待消息... (按 Ctrl+C 退出)\n")
    
    def listen(self):
        while True:
            try:
                data = self.sock.recv(4096)
                if data:
                    self._print_message(data)
            except KeyboardInterrupt:
                print("\n👋 退出")
                break
            except Exception as e:
                print(f"错误: {e}")
                break
    
    def _print_message(self, data):
        """打印接收到的消息"""
        try:
            decoded = data.decode()
            # 简单解析
            lines = decoded.split('\r\n')
            # 查找消息内容
            for i, line in enumerate(lines):
                if line == 'message' and i + 2 < len(lines):
                    channel = lines[i + 2] if i + 2 < len(lines) else '?'
                    message = lines[i + 4] if i + 4 < len(lines) else '?'
                    print(f"\n📩 收到 [{channel}] 消息: {message}")
                    print("等待消息...", end='', flush=True)
        except:
            print(f"\n📩 收到: {data[:100]}...")

def main():
    channel = sys.argv[1] if len(sys.argv) > 1 else "news"
    print(f"\n订阅频道: {channel}")
    
    sub = Subscriber(channel)
    if not sub.connect():
        return
    
    sub.subscribe()
    sub.listen()

if __name__ == "__main__":
    main()