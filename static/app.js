// KV 存储管理平台 - 前端应用

var API_BASE = '';

var appState = {
    token: localStorage.getItem('token') || '',
    username: localStorage.getItem('username') || '',
    role: localStorage.getItem('role') || '',
    currentPage: 'dashboard',
};

var pages = {
    dashboard: 'dashboard-page',
    keys: 'keys-page',
    triggers: 'triggers-page',
    connections: 'connections-page',
    slowlog: 'slowlog-page',
    audit: 'audit-page',
    users: 'users-page',
    config: 'config-page',
};

document.addEventListener('DOMContentLoaded', function() {
    checkAuth();
    setupNavigation();
    setupLoginForm();
    setupConfigSave();
});

function checkAuth() {
    if (appState.token) {
        showMainApp();
        loadDashboard();
    } else {
        showLoginPage();
    }
}

function showLoginPage() {
    var loginPage = document.getElementById('login-page');
    if (loginPage) loginPage.classList.remove('hidden');
    
    var allPages = document.querySelectorAll('.page:not(#login-page)');
    for (var i = 0; i < allPages.length; i++) {
        allPages[i].classList.add('hidden');
    }
    
    var sidebar = document.querySelector('.sidebar');
    if (sidebar) sidebar.classList.add('hidden');
    
    var mainContent = document.querySelector('.main-content');
    if (mainContent) mainContent.classList.add('fullwidth');
    
    var usernameDisplay = document.getElementById('username-display');
    if (usernameDisplay) usernameDisplay.textContent = '未登录';

    document.body.classList.remove('logged-in-admin');
}

function showMainApp() {
    var loginPage = document.getElementById('login-page');
    if (loginPage) loginPage.classList.add('hidden');
    
    var sidebar = document.querySelector('.sidebar');
    if (sidebar) sidebar.classList.remove('hidden');
    
    var mainContent = document.querySelector('.main-content');
    if (mainContent) mainContent.classList.remove('fullwidth');
    
    var usernameDisplay = document.getElementById('username-display');
    if (usernameDisplay) usernameDisplay.textContent = appState.username;
    
    var infoRole = document.getElementById('info-role');
    if (infoRole) infoRole.textContent = appState.role;
    
    var addKeyBtn = document.getElementById('add-key-btn');
    if (addKeyBtn) {
        addKeyBtn.style.display = appState.role === 'admin' ? '' : 'none';
    }

    if (appState.role === 'admin') {
        document.body.classList.add('logged-in-admin');
        var configEditor = document.getElementById('config-editor');
        if (configEditor) configEditor.style.display = 'block';
    }
    navigateTo(appState.currentPage);
}

function setupLoginForm() {
    var loginForm = document.getElementById('login-form');
    if (!loginForm) return;
    
    loginForm.addEventListener('submit', async function(e) {
        e.preventDefault();
        
        var username = document.getElementById('username').value;
        var password = document.getElementById('password').value;
        var errorDiv = document.getElementById('login-error');
        
        if (errorDiv) errorDiv.textContent = '';
        
        try {
            var response = await fetch(API_BASE + '/api/login', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ username: username, password: password }),
            });
            
            var data = await response.json();
            
            if (data.success) {
                appState.token = data.data.token;
                appState.username = data.data.username;
                appState.role = data.data.role;
                
                localStorage.setItem('token', data.data.token);
                localStorage.setItem('username', data.data.username);
                localStorage.setItem('role', data.data.role);
                
                showMainApp();
                loadDashboard();
            } else {
                if (errorDiv) errorDiv.textContent = data.error || '登录失败';
            }
        } catch (error) {
            if (errorDiv) errorDiv.textContent = '网络错误，请检查服务是否启动';
            console.error('登录错误:', error);
        }
    });
    
    var logoutBtn = document.getElementById('logout-btn');
    if (logoutBtn) {
        logoutBtn.addEventListener('click', function() {
            localStorage.clear();
            appState.token = '';
            appState.username = '';
            appState.role = '';
            showLoginPage();
        });
    }
}

function setupNavigation() {
    var navItems = document.querySelectorAll('.nav-item');
    for (var i = 0; i < navItems.length; i++) {
        (function(item) {
            item.addEventListener('click', function(e) {
                e.preventDefault();
                var page = this.dataset.page;
                navigateTo(page);
            });
        })(navItems[i]);
    }
}

function navigateTo(page) {
    appState.currentPage = page;
    
    var navItems = document.querySelectorAll('.nav-item');
    for (var i = 0; i < navItems.length; i++) {
        if (navItems[i].dataset.page === page) {
            navItems[i].classList.add('active');
        } else {
            navItems[i].classList.remove('active');
        }
    }
    
    var pageIds = Object.values(pages);
    for (var j = 0; j < pageIds.length; j++) {
        var el = document.getElementById(pageIds[j]);
        if (el) el.classList.add('hidden');
    }
    
    var targetId = pages[page];
    if (targetId) {
        var targetEl = document.getElementById(targetId);
        if (targetEl) targetEl.classList.remove('hidden');
    }
    
    switch (page) {
        case 'dashboard': loadDashboard(); break;
        case 'keys': loadKeys(''); break;
        case 'triggers': loadTriggers(); break;
        case 'connections': loadConnections(); break;
        case 'slowlog': loadSlowLog(); break;
        case 'audit': loadAuditLog(); break;
        case 'users': loadUsers(); break;
        case 'config': loadConfig(); break;
    }
}

async function apiRequest(endpoint, options) {
    if (!options) options = {};
    
    var headers = {
        'Content-Type': 'application/json',
    };
    
    if (appState.token) {
        headers['Authorization'] = 'Bearer ' + appState.token;
    }
    
    if (options.headers) {
        for (var key in options.headers) {
            headers[key] = options.headers[key];
        }
    }
    
    var fetchOptions = {
        method: options.method || 'GET',
        headers: headers,
    };
    
    if (options.body) {
        fetchOptions.body = options.body;
    }
    
    console.log('API 请求:', endpoint, fetchOptions.method);
    
    var response = await fetch(API_BASE + endpoint, fetchOptions);
    
    console.log('API 响应:', endpoint, '状态码:', response.status);
    
    if (response.status === 401) {
        localStorage.clear();
        appState.token = '';
        showLoginPage();
        throw new Error('登录已过期，请重新登录');
    }
    
    if (response.status === 405) {
        console.error('405 Method Not Allowed:', endpoint, fetchOptions.method);
        throw new Error('请求方法不允许 (405): ' + endpoint + ' [' + fetchOptions.method + ']');
    }
    
    return response.json();
}

async function loadDashboard() {
    try {
        var data = await apiRequest('/api/stats');
        if (data.success) {
            var stats = data.data;
            var statKeys = document.getElementById('stat-keys');
            var statConnections = document.getElementById('stat-connections');
            var statChannels = document.getElementById('stat-channels');
            var statMemory = document.getElementById('stat-memory');
            
            if (statKeys) statKeys.textContent = stats.key_count;
            if (statConnections) statConnections.textContent = stats.connection_count;
            if (statChannels) statChannels.textContent = stats.channel_count;
            if (statMemory) statMemory.textContent = stats.memory_usage_mb.toFixed(2) + ' MB';
        }
    } catch (error) {
        console.error('加载仪表盘失败:', error);
    }
}

async function loadKeys(searchTerm) {
    if (!searchTerm || typeof searchTerm !== 'string') {
        searchTerm = '';
    }
    
    try {
        var data = await apiRequest('/api/keys');
        if (data.success) {
            var tbody = document.getElementById('keys-tbody');
            if (!tbody) return;
            
            var filteredKeys = data.data.keys;
            
            if (searchTerm.length > 0) {
                filteredKeys = filteredKeys.filter(function(keyInfo) {
                    return keyInfo.key.toLowerCase().indexOf(searchTerm.toLowerCase()) >= 0;
                });
            }
            
            if (filteredKeys.length === 0) {
                tbody.innerHTML = '<tr><td colspan="4" style="text-align:center;padding:40px;color:#94a3b8;">暂无数据</td></tr>';
            } else {
                var html = '';
                for (var i = 0; i < filteredKeys.length; i++) {
                    var key = filteredKeys[i];
                    var safeKey = escapeHtml(key.key);
                    var safeValue = escapeHtml(key.value || '');
                    var escapedKey = escapeAttr(key.key);
                    var escapedValue = escapeAttr(key.value || '');
                    
                    html += '<tr>' +
                        '<td>' + safeKey + '</td>' +
                        '<td style="max-width:300px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">' + safeValue + '</td>' +
                        '<td>' + formatTTL(key.ttl) + '</td>' +
                        '<td>';
                    
                    if (appState.role === 'admin') {
                        html += '<button class="btn btn-sm" onclick="editKey(\'' + escapedKey + '\', \'' + escapedValue + '\')">编辑</button> ' +
                                '<button class="btn btn-sm btn-danger" onclick="deleteKey(\'' + escapedKey + '\')">删除</button>';
                    } else {
                        html += '<span style="color:#94a3b8;">只读</span>';
                    }
                    
                    html += '</td></tr>';
                }
                tbody.innerHTML = html;
            }
            
            var totalEl = document.getElementById('keys-total');
            if (totalEl) {
                totalEl.textContent = '共 ' + filteredKeys.length + ' 条记录';
            }
        }
    } catch (error) {
        console.error('加载键列表失败:', error);
    }
}

function refreshKeys() {
    var searchInput = document.getElementById('key-search');
    if (searchInput) {
        searchInput.value = '';
    }
    loadKeys('');
}

function searchKeys() {
    var searchInput = document.getElementById('key-search');
    var term = searchInput ? searchInput.value : '';
    loadKeys(term);
}

function editKey(key, value) {
    if (appState.role !== 'admin') {
        alert('权限不足，仅管理员可编辑');
        return;
    }
    
    var isNew = !key || key.length === 0;
    
    var titleEl = document.getElementById('key-editor-title');
    var keyInput = document.getElementById('edit-key');
    var valueInput = document.getElementById('edit-value');
    var ttlInput = document.getElementById('edit-ttl');
    var modal = document.getElementById('key-editor-modal');
    
    if (titleEl) titleEl.textContent = isNew ? '添加键值对' : '编辑键值对';
    if (keyInput) {
        keyInput.value = key || '';
        keyInput.disabled = !isNew;
    }
    if (valueInput) valueInput.value = value || '';
    if (ttlInput) ttlInput.value = 0;
    if (modal) modal.classList.remove('hidden');
}

function closeKeyEditor() {
    var modal = document.getElementById('key-editor-modal');
    if (modal) modal.classList.add('hidden');
}

async function saveKey() {
    if (appState.role !== 'admin') {
        alert('权限不足');
        return;
    }
    
    var keyInput = document.getElementById('edit-key');
    var valueInput = document.getElementById('edit-value');
    var ttlInput = document.getElementById('edit-ttl');
    
    if (!keyInput || !valueInput || !ttlInput) return;
    
    var key = keyInput.value.trim();
    var value = valueInput.value;
    var ttl = parseInt(ttlInput.value) || 0;
    
    if (!key) {
        alert('请输入键名');
        return;
    }
    
    var isNew = !keyInput.disabled;
    
    var body = {
        action: isNew ? 'add' : 'edit',
        key: key,
        value: value,
        ttl: ttl > 0 ? ttl : null
    };
    
    console.log('保存键:', '/api/key', body);
    
    try {
        var data = await apiRequest('/api/key', {
            method: 'POST',
            body: JSON.stringify(body),
        });
        
        if (data.success) {
            closeKeyEditor();
            refreshKeys();
            loadDashboard();
        } else {
            alert('保存失败: ' + (data.error || '未知错误'));
        }
    } catch (error) {
        console.error('保存失败:', error);
        alert('网络错误: ' + error.message);
    }
}

async function deleteKey(key) {
    if (appState.role !== 'admin') {
        alert('权限不足，仅管理员可删除');
        return;
    }
    
    if (!confirm('确定要删除键 "' + key + '" 吗？此操作不可恢复。')) {
        return;
    }
    
    var body = {
        action: 'delete',
        key: key
    };
    
    console.log('删除键:', '/api/key', body);
    
    try {
        var data = await apiRequest('/api/key', {
            method: 'POST',
            body: JSON.stringify(body),
        });
        
        console.log('删除响应:', data);
        
        if (data.success) {
            refreshKeys();
            loadDashboard();
        } else {
            alert('删除失败: ' + (data.error || '未知错误'));
        }
    } catch (error) {
        console.error('删除失败:', error);
        alert('网络错误: ' + error.message);
    }
}

// ==================== 触发器相关函数 ====================

async function loadTriggers() {
    var addBtn = document.getElementById('add-trigger-btn');
    if (addBtn) addBtn.style.display = appState.role === 'admin' ? '' : 'none';

    try {
        var data = await apiRequest('/api/triggers');
        if (data.success) {
            var tbody = document.getElementById('triggers-tbody');
            if (!tbody) return;

            var triggers = data.data.triggers;
            if (triggers.length === 0) {
                tbody.innerHTML = '<tr><td colspan="5" style="text-align:center;padding:40px;color:#94a3b8;">暂无触发器，点击「添加触发器」创建</td></tr>';
            } else {
                var html = '';
                for (var i = 0; i < triggers.length; i++) {
                    var t = triggers[i];
                    
                    // 状态徽章 + 切换按钮
                    var statusHtml = '';
                    if (appState.role === 'admin') {
                        statusHtml = 
                            '<span style="display:flex;align-items:center;gap:8px;">' +
                            (t.enabled 
                                ? '<span style="color:#22c55e;">● 启用</span>' 
                                : '<span style="color:#94a3b8;">○ 停用</span>') +
                            ' <button class="btn btn-sm ' + (t.enabled ? 'btn-warning' : 'btn-success') + '" ' +
                            'onclick="toggleTrigger(\'' + escapeAttr(t.id) + '\', \'' + escapeAttr(t.name) + '\', ' + t.enabled + ')">' +
                            (t.enabled ? '停用' : '启用') +
                            '</button>' +
                            '</span>';
                    } else {
                        statusHtml = t.enabled
                            ? '<span style="color:#22c55e;">● 启用</span>'
                            : '<span style="color:#94a3b8;">○ 停用</span>';
                    }
                    
                    // 操作按钮
                    var actions = '';
                    if (appState.role === 'admin') {
                        actions = '<button class="btn btn-sm btn-danger" onclick="deleteTrigger(\'' +
                            escapeAttr(t.id) + '\', \'' + escapeAttr(t.name) + '\')">删除</button>';
                    }
                    
                    html += '<tr>' +
                        '<td>' + escapeHtml(t.name) + '</td>' +
                        '<td><code>' + escapeHtml(t.event_type) + '</code></td>' +
                        '<td><code>' + escapeHtml(t.key_pattern) + '</code></td>' +
                        '<td>' + statusHtml + '</td>' +
                        '<td>' + (actions || '<span style="color:#94a3b8;">-</span>') + '</td>' +
                    '</tr>';
                }
                tbody.innerHTML = html;
            }
        }
    } catch (error) {
        console.error('加载触发器失败:', error);
    }

    loadTriggerLogs();
}

// 切换触发器状态
async function toggleTrigger(id, name, currentStatus) {
    if (appState.role !== 'admin') {
        alert('权限不足，仅管理员可操作触发器');
        return;
    }
    
    var action = currentStatus ? '停用' : '启用';
    if (!confirm('确定要' + action + '触发器「' + name + '」吗？')) {
        return;
    }
    
    try {
        var data = await apiRequest('/api/triggers/' + id + '/toggle', {
            method: 'POST',
        });
        
        if (data.success) {
            loadTriggers(); // 刷新触发器列表
        } else {
            alert('操作失败: ' + (data.error || '未知错误'));
        }
    } catch (error) {
        console.error('切换触发器状态失败:', error);
        alert('网络错误: ' + error.message);
    }
}

async function loadTriggerLogs() {
    try {
        var data = await apiRequest('/api/trigger-logs');
        if (!data.success) return;

        var tbody = document.getElementById('trigger-logs-tbody');
        if (!tbody) return;

        var logs = data.data.logs;
        if (logs.length === 0) {
            tbody.innerHTML = '<tr><td colspan="6" style="text-align:center;padding:24px;color:#94a3b8;">暂无执行记录</td></tr>';
            return;
        }

        var html = '';
        for (var i = 0; i < logs.length; i++) {
            var l = logs[i];
            var date = new Date(l.timestamp * 1000);
            var timeStr = date.toLocaleString('zh-CN');
            var resultBadge = l.success
                ? '<span style="color:#22c55e;">成功</span>'
                : '<span style="color:#ef4444;">失败</span>';
            var outputStr = '';
            if (l.error) {
                outputStr = '<span style="color:#ef4444;">' + escapeHtml(l.error.substring(0, 80)) + '</span>';
            } else if (l.output && l.output.length > 0) {
                outputStr = escapeHtml(l.output.join(' | ').substring(0, 80));
            } else {
                outputStr = '<span style="color:#94a3b8;">（无输出）</span>';
            }
            html += '<tr>' +
                '<td style="white-space:nowrap;">' + timeStr + '</td>' +
                '<td>' + escapeHtml(l.trigger_name) + '</td>' +
                '<td><code>' + escapeHtml(l.event_type) + '</code></td>' +
                '<td><code>' + escapeHtml(l.key) + '</code></td>' +
                '<td>' + resultBadge + '</td>' +
                '<td style="max-width:240px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;">' + outputStr + '</td>' +
            '</tr>';
        }
        tbody.innerHTML = html;
    } catch (error) {
        console.error('加载触发器日志失败:', error);
    }
}

function showAddTriggerModal() {
    if (appState.role !== 'admin') { alert('权限不足'); return; }
    var modal = document.getElementById('trigger-editor-modal');
    if (modal) modal.classList.remove('hidden');
}

function closeAddTriggerModal() {
    var modal = document.getElementById('trigger-editor-modal');
    if (modal) modal.classList.add('hidden');
}

async function saveTrigger() {
    if (appState.role !== 'admin') { alert('权限不足'); return; }

    var name = document.getElementById('trigger-name').value.trim();
    var eventType = document.getElementById('trigger-event-type').value;
    var keyPattern = document.getElementById('trigger-key-pattern').value.trim() || '*';
    var script = document.getElementById('trigger-script').value;

    if (!name) { alert('请输入触发器名称'); return; }
    if (!script.trim()) { alert('请输入脚本内容'); return; }

    try {
        var data = await apiRequest('/api/triggers', {
            method: 'POST',
            body: JSON.stringify({
                name: name,
                event_type: eventType,
                key_pattern: keyPattern,
                script: script,
            }),
        });

        if (data.success) {
            closeAddTriggerModal();
            document.getElementById('trigger-name').value = '';
            document.getElementById('trigger-key-pattern').value = '';
            document.getElementById('trigger-script').value = '';
            loadTriggers();
        } else {
            alert('创建失败: ' + (data.error || '未知错误'));
        }
    } catch (error) {
        alert('网络错误: ' + error.message);
    }
}

async function deleteTrigger(id, name) {
    if (appState.role !== 'admin') { alert('权限不足'); return; }
    if (!confirm('确定要删除触发器「' + name + '」吗？')) return;

    try {
        var data = await apiRequest('/api/triggers', {
            method: 'POST',
            body: JSON.stringify({ action: 'delete', id: id }),
        });
        if (data.success) {
            loadTriggers();
        } else {
            alert('删除失败: ' + (data.error || '未知错误'));
        }
    } catch (error) {
        alert('网络错误: ' + error.message);
    }
}

// ==================== 连接管理 ====================

async function loadConnections() {
    try {
        var data = await apiRequest('/api/connections');
        if (data.success) {
            var tbody = document.getElementById('connections-tbody');
            if (!tbody) return;
            
            if (data.data.connections.length === 0) {
                tbody.innerHTML = '<tr><td colspan="5" style="text-align:center;padding:40px;color:#94a3b8;">暂无活跃连接</td></tr>';
            } else {
                var html = '';
                for (var i = 0; i < data.data.connections.length; i++) {
                    var conn = data.data.connections[i];
                    html += '<tr>' +
                        '<td>' + escapeHtml(conn.id.substring(0, 8)) + '...</td>' +
                        '<td>' + escapeHtml(conn.peer_addr) + '</td>' +
                        '<td>' + formatDuration(conn.connected_duration_secs) + '</td>' +
                        '<td>' + conn.cmd_count + '</td>' +
                        '<td>' + escapeHtml(conn.last_cmd || '-') + '</td>' +
                    '</tr>';
                }
                tbody.innerHTML = html;
            }
        }
    } catch (error) {
        console.error('加载连接列表失败:', error);
    }
}

// ==================== 慢查询 ====================

async function loadSlowLog() {
    try {
        var data = await apiRequest('/api/slowlog');
        if (data.success) {
            var tbody = document.getElementById('slowlog-tbody');
            if (!tbody) return;
            
            if (data.data.slow_queries.length === 0) {
                tbody.innerHTML = '<tr><td colspan="4" style="text-align:center;padding:40px;color:#94a3b8;">暂无慢查询记录</td></tr>';
            } else {
                var html = '';
                for (var i = 0; i < data.data.slow_queries.length; i++) {
                    var q = data.data.slow_queries[i];
                    var date = new Date(q.timestamp * 1000);
                    var timeStr = date.toLocaleString('zh-CN');
                    html += '<tr>' +
                        '<td>' + timeStr + '</td>' +
                        '<td>' + escapeHtml(q.command) + '</td>' +
                        '<td>' + q.duration_ms + '</td>' +
                        '<td>' + escapeHtml(q.client) + '</td>' +
                    '</tr>';
                }
                tbody.innerHTML = html;
            }
        }
    } catch (error) {
        console.error('加载慢查询失败:', error);
    }
}

// ==================== 审计日志 ====================

async function loadAuditLog() {
    try {
        var data = await apiRequest('/api/audit');
        if (data.success) {
            var tbody = document.getElementById('audit-tbody');
            if (!tbody) return;
            
            if (data.data.logs.length === 0) {
                tbody.innerHTML = '<tr><td colspan="5" style="text-align:center;padding:40px;color:#94a3b8;">暂无审计日志</td></tr>';
            } else {
                var html = '';
                for (var i = 0; i < data.data.logs.length; i++) {
                    var log = data.data.logs[i];
                    var date = new Date(log.timestamp * 1000);
                    var timeStr = date.toLocaleString('zh-CN');
                    html += '<tr>' +
                        '<td>' + timeStr + '</td>' +
                        '<td>' + escapeHtml(log.username) + '</td>' +
                        '<td>' + escapeHtml(log.action) + '</td>' +
                        '<td>' + escapeHtml(log.detail || '-') + '</td>' +
                        '<td>' + escapeHtml(log.ip) + '</td>' +
                    '</tr>';
                }
                tbody.innerHTML = html;
            }
        }
    } catch (error) {
        console.error('加载审计日志失败:', error);
    }
}

// ========== 配置页面 ==========

async function loadConfig() {
    try {
        var data = await apiRequest('/api/config');
        if (data.success) {
            var cfg = data.data;
            
            // 只读配置
            var configMaxConn = document.getElementById('config-max-connections');
            var configIdleTimeout = document.getElementById('config-idle-timeout');
            var configMaxFrame = document.getElementById('config-max-frame');
            var configSlowThreshold = document.getElementById('config-slow-threshold');
            var configTcpPort = document.getElementById('config-tcp-port');
            var configWebPort = document.getElementById('config-web-port');
            
            if (configMaxConn) configMaxConn.textContent = cfg.max_connections;
            if (configIdleTimeout) configIdleTimeout.textContent = cfg.idle_timeout_seconds || 300;
            if (configMaxFrame) configMaxFrame.textContent = cfg.max_frame_size_mb || 1;
            if (configSlowThreshold) configSlowThreshold.textContent = cfg.slow_query_threshold_ms || 2;
            if (configTcpPort) configTcpPort.textContent = cfg.default_port || 6379;
            if (configWebPort) configWebPort.textContent = cfg.web_port || 8080;
            
            // 可编辑配置
            var maxConnInput = document.getElementById('config-max-connections-input');
            var slowThresholdInput = document.getElementById('config-slow-threshold-input');
            var rateLimitEnabled = document.getElementById('config-rate-limit-enabled');
            var rateLimitCapacity = document.getElementById('config-rate-limit-capacity');
            var rateLimitRefill = document.getElementById('config-rate-limit-refill');
            var logLevel = document.getElementById('config-log-level');
            var triggerTimeout = document.getElementById('config-trigger-timeout');
            
            if (maxConnInput) maxConnInput.value = cfg.max_connections;
            if (slowThresholdInput) slowThresholdInput.value = cfg.slow_query_threshold_ms;
            if (rateLimitEnabled) rateLimitEnabled.checked = cfg.rate_limit_enabled !== false;
            if (rateLimitCapacity) rateLimitCapacity.value = cfg.rate_limit_capacity || 200;
            if (rateLimitRefill) rateLimitRefill.value = cfg.rate_limit_refill_rate || 100;
            if (logLevel) logLevel.value = cfg.log_level || 'info';
            if (triggerTimeout) triggerTimeout.value = cfg.trigger_timeout_secs || 5;
        }
    } catch (error) {
        console.error('加载配置失败:', error);
    }
}

function setupConfigSave() {
    var saveBtn = document.getElementById('save-config-btn');
    if (saveBtn) {
        saveBtn.addEventListener('click', saveConfig);
    }
}

async function saveConfig() {
    if (appState.role !== 'admin') {
        alert('权限不足，仅管理员可修改配置');
        return;
    }
    
    var config = {
        max_connections: parseInt(document.getElementById('config-max-connections-input')?.value) || 1000,
        rate_limit_enabled: document.getElementById('config-rate-limit-enabled')?.checked || false,
        rate_limit_capacity: parseInt(document.getElementById('config-rate-limit-capacity')?.value) || 200,
        rate_limit_refill_rate: parseInt(document.getElementById('config-rate-limit-refill')?.value) || 100,
        log_level: document.getElementById('config-log-level')?.value || 'info',
        slow_query_threshold_ms: parseInt(document.getElementById('config-slow-threshold-input')?.value) || 2,
        max_key_size: 1024,
        max_value_size: 1048576,
        enable_triggers: true,
        trigger_timeout_secs: parseInt(document.getElementById('config-trigger-timeout')?.value) || 5,
    };
    
    try {
        var data = await apiRequest('/api/config', {
            method: 'PUT',
            body: JSON.stringify(config),
        });
        
        if (data.success) {
            alert('配置已更新成功');
            loadConfig();
        } else {
            alert('更新失败: ' + (data.error || '未知错误'));
        }
    } catch (error) {
        alert('网络错误: ' + error.message);
    }
}

// ==================== 用户管理 ====================

async function createUser() {
    var username = document.getElementById('new-username').value.trim();
    var password = document.getElementById('new-password').value;
    var role = document.getElementById('new-role').value;
    var resultEl = document.getElementById('create-user-result');
    if (!username || !password) { if (resultEl) resultEl.innerHTML = '<span style="color:#ef4444;">请输入用户名和密码</span>'; return; }
    try {
        var data = await apiRequest('/api/users', { method: 'POST', body: JSON.stringify({ username: username, password: password, role: role }) });
        if (data.success) { if (resultEl) resultEl.innerHTML = '<span style="color:#22c55e;">✅ 创建成功</span>'; document.getElementById('new-username').value = ''; document.getElementById('new-password').value = ''; loadUsers(); }
        else { if (resultEl) resultEl.innerHTML = '<span style="color:#ef4444;">❌ ' + (data.error || '失败') + '</span>'; }
    } catch (e) { if (resultEl) resultEl.innerHTML = '<span style="color:#ef4444;">网络错误</span>'; }
}

async function loadUsers() {
    try {
        var data = await apiRequest('/api/users');
        if (data.success) {
            var tbody = document.getElementById('users-tbody'); if (!tbody) return;
            var users = data.data.users;
            document.getElementById('users-total').textContent = '共 ' + users.length + ' 条记录';
            if (users.length === 0) { tbody.innerHTML = '<tr><td colspan="4" style="text-align:center;padding:40px;color:#94a3b8;">暂无用户</td></tr>'; return; }
            var html = '';
            for (var i = 0; i < users.length; i++) {
                var u = users[i], d = new Date(u.created_at * 1000).toLocaleString('zh-CN');
                html += '<tr><td>' + escapeHtml(u.username) + '</td><td><code>' + escapeHtml(u.role) + '</code></td><td>' + d + '</td><td>' +
                    (u.username !== 'admin' ? '<select id="role-' + u.username + '" style="padding:4px;font-size:12px;"><option value="user"' + (u.role==='user'?' selected':'') + '>user</option><option value="readonly"' + (u.role==='readonly'?' selected':'') + '>readonly</option><option value="admin"' + (u.role==='admin'?' selected':'') + '>admin</option></select> <button class="btn btn-sm" onclick="updateUserRole(\'' + escapeAttr(u.username) + '\')">改角色</button> <button class="btn btn-sm btn-danger" onclick="deleteUser(\'' + escapeAttr(u.username) + '\')">删除</button>' : '<span style="color:#94a3b8;">内置管理员</span>') + '</td></tr>';
            }
            tbody.innerHTML = html;
        }
    } catch (e) { console.error('加载用户失败:', e); }
}

async function updateUserRole(username) {
    var sel = document.getElementById('role-' + username); if (!sel) return;
    try { var d = await apiRequest('/api/users/manage', { method: 'POST', body: JSON.stringify({ action: 'update_role', username: username, role: sel.value }) }); if (d.success) loadUsers(); else alert(d.error || '失败'); } catch (e) { alert('网络错误'); }
}

async function deleteUser(username) {
    if (!confirm('确定删除用户 "' + username + '" 吗？')) return;
    try { var d = await apiRequest('/api/users/manage', { method: 'POST', body: JSON.stringify({ action: 'delete', username: username }) }); if (d.success) loadUsers(); else alert(d.error || '失败'); } catch (e) { alert('网络错误'); }
}

// ==================== 工具函数 ====================

function escapeHtml(str) {
    if (!str) return '';
    var div = document.createElement('div');
    div.textContent = str;
    return div.innerHTML;
}

function escapeAttr(str) {
    if (!str) return '';
    return str
        .replace(/&/g, '&amp;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#39;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/\\/g, '\\\\');
}

function formatTTL(ttl) {
    if (ttl === -1) return '永久';
    if (ttl === -2) return '已过期';
    return ttl + '秒';
}

function formatDuration(seconds) {
    if (seconds < 60) return seconds + '秒';
    if (seconds < 3600) return Math.floor(seconds / 60) + '分' + (seconds % 60) + '秒';
    return Math.floor(seconds / 3600) + '时' + Math.floor((seconds % 3600) / 60) + '分';
}