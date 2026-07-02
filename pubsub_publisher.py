#!/usr/bin/env python3
"""
独立的发布者脚本
用法: python pubsub_publisher.py [频道名] [消息]
"""
import socket
import sys

class Publisher:
    def __init__(self, host='localhost', port=6379):
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.sock.connect((self.host, self.port))
    
    def publish(self, channel, message):
        cmd = f"*3\r\n$7\r\nPUBLISH\r\n${len(channel)}\r\n{channel}\r\n${len(message)}\r\n{message}\r\n"
        self.sock.send(cmd.encode())
        response = self.sock.recv(4096).decode()
        return response
    
    def close(self):
        self.sock.close()

def main():
    channel = sys.argv[1] if len(sys.argv) > 1 else "news"
    message = sys.argv[2] if len(sys.argv) > 2 else "Hello World!"
    
    pub = Publisher()
    response = pub.publish(channel, message)
    print(f"📤 发布到 [{channel}]: {message}")
    print(f"响应: {response.strip()}")
    pub.close()

if __name__ == "__main__":
    main()