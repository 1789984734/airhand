# 原生播放器：Windows 端到端对比与稳定性测试

## GPUI 回环：GPU 表面与 CPU 回读

[`tools/benchmark-playback.py`](../tools/benchmark-playback.py) 在同一份 GPUI 构建中切换两条路径：`G` 直接呈现 GPU 解码表面，`R` 强制回读、转 RGBA 后再上传。每轮启动独立的中转、[模拟被控端](../crates/airhand-mobile/examples/synthetic_host.rs)和 GPUI，使用回环地址、临时身份和独立目录。仅向测试窗口输入临时控制码和配对码，不采集用户桌面。

在仓库根目录执行，需要 Windows 图形会话、Python 3 和可用的 DXVA / D3D11。不要遮挡或最小化测试窗口，也不要同时跑构建或其他压力测试。

```powershell
cargo build --locked --release -p airhand-server
cargo build --locked --release -p airhand-mobile --features synthetic-host --example synthetic_host
cargo build --locked --profile perf --features loopback-bench --manifest-path desktop/Cargo.toml
python tools/benchmark-playback.py --order RGGR --secs 15 --gate
```

`perf` 使用 release 优化但关闭 LTO。模拟被控端用 OpenH264 产生 1280×720、30 FPS、4 Mbps 的 H.264 测试画面。强制中转，关闭声音及自适应。用 Windows QPC 记录画面就绪、编码结束和 DXGI `Present` 返回时刻。每轮略去首尾各一秒，其余帧合并计算均值和最近秩 P95。提交不代表 GPU 完成、显示器扫描或用户输入到出光。

脚本将汇总指标写入 `artifacts/benchmarks/playback-*.json`。`--order G` 可单独跑 GPU。`--gate` 要求两条路径轮数相同，比较下面四项延迟及缺序号数，允许 GPU 帧率比回读低至多 1%。可选 `--encoder-cpu N` 仅固定模拟编码线程，默认不固定。不要混合两种调度条件下的结果。

示例：Windows 11、i9-13980HX、RTX 4080 Laptop 上 `--order RGGR --secs 6 --gate --encoder-cpu 6` 的短测：

| 指标 | CPU 回读 | GPU 直呈 | 耗时降低 |
|---|---:|---:|---:|
| 编码结束 → 提交，均值 | 8.094 ms | 0.763 ms | 90.6% |
| 编码结束 → 提交，P95 | 10.224 ms | 0.967 ms | 90.5% |
| 画面就绪 → 提交，均值 | 19.125 ms | 11.481 ms | 40.0% |
| 画面就绪 → 提交，P95 | 22.481 ms | 13.421 ms | 40.3% |
| 平均提交帧率 | 29.40 | 29.25 | — |
| 样本数 / 窗口内缺序号 | 235 / 0 | 234 / 0 | — |

这是同一原生程序两条路径的对比，不是版本间加速比例。编码后区间仍包含中转和传输，端到端还包含编码器的调度波动。发布前应在独立被控机上做更长的稳定负载测试。

## 会话监控与故障恢复

「会话工具 → 性能」分开统计网络接收、解码、提交成功、回退、丢弃、错误和恢复请求。每路独立计数，队列有界；停用、换屏和重连后旧解码器不能更新新画面。每秒按会话统计刷新，不为统计逐帧唤醒 UI。`AIRHAND_FRAME_TRACE=1` 且开启 `airhand_frames=info` 时可按序号排查本地排队、解码、渲染等待及提交。默认不开启，不上传。

正式远程会话不共享 QPC。桌面被控端用可选 Pong 字段返回采集单调时钟，控制端至少等两个一致的往返样本，按较短 RTT 的中点估算偏移并显示不确定度。缺少采集时间、时间跳变、样本过期或无法观测的提交阶段显示 `—`，不拿 ACK 时间冒充显示时间。Windows 应用和桌面共用此时钟。GPUI 内存回退和 Linux 的异步 GStreamer 仅报告交付/入队。

对比播放路径时，请在新会话中测试，不要打开单独的显示器窗口或 [Airhand Screen → OBS](usage.zh-CN.md#airhand-screen-输出到-obs)。这些输出可能需要从 GPU 回读画面。Windows / Linux 上的 OBS 输出还需要本机 USB/IP 驱动。

**资源检查**：每轮用本地产生的 640×360 H.264 关键帧，创建真实窗口、交换链、MF 解码器并确认 GPU 提交；再次投递后交替先关闭解码器或呈现器，核对窗口、弱引用及登记表都已释放。预热 6 次后单独测 1,000 次：

| 额外开关次数 | 0 | 250 | 500 | 750 | 1,000 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 进程句柄 | 277 | 277 | 277 | 277 | 273 |
| 私有内存（MiB） | 54.7 | 76.8 | 80.0 | 84.0 | 86.4 |

USER / GDI 对象净变化均为 0，私有内存 +31.7 MiB，工作集 +42.6 MiB。通过当前测试阈值（私有内存最多 +64 MiB、句柄 +16、USER/GDI 各 +2），**不等于已证明没有缓慢泄漏**，也没有测量显存。一次独立的切换编码测试曾报 H.264 无 DXVA 表面，随后完整的 53 项播放器测试及额外 6 次切换复测均通过，仍应继续观察。

```powershell
$env:AIRHAND_STRESS_CYCLES = "1000"
cargo test --locked --release --manifest-path desktop/player/Cargo.toml --lib repeated_create_close -- --ignored --test-threads=1 --nocapture
Remove-Item Env:AIRHAND_STRESS_CYCLES
```

## 独立微基准：GPU 路径与 CPU 回读

测试对象是 `desktop/player` 的**解码到 GPU 完成绘制**阶段，不含网络往返和显示器出光。

机器：Windows 11，Core i9-13980HX，D3D11 实际适配器为 NVIDIA GeForce RTX 4080 Laptop GPU，驱动 32.0.16.2101。Rust Release 构建，系统已安装 HEVC 和 AV1 视频扩展。

| 场景 | 回读均值 → GPU 均值 (ms) | 耗时降低 | P95 回读 → GPU (ms) | CPU 时间回读 → GPU (ms/帧) |
| --- | ---: | ---: | ---: | ---: |
| 1080p H.264 | 10.359 → 1.938 | 81.3% | 12.086 → 3.058 | 3.223 → 0.326 |
| 1080p HEVC | 10.391 → 1.106 | 89.4% | 12.447 → 1.488 | 3.451 → 0.391 |
| 1080p AV1 Main | 10.510 → 1.608 | 84.7% | 12.986 → 2.538 | 3.092 → 0.260 |
| 4K H.264 | 32.072 → 4.930 | 84.6% | 46.754 → 7.182 | 11.393 → 0.553 |
| 4K HEVC | 24.411 → 3.264 | 86.6% | 29.449 → 5.383 | 12.337 → 0.618 |
| 4K AV1 Main | 25.124 → 3.937 | 84.3% | 30.825 → 6.677 | 12.272 → 0.618 |
| RIV：1080p 底图 + 720p H.264 视频窗口 | 11.410 → 1.305 | 88.6% | 13.236 → 1.864 | 4.036 → 0.716 |

### 方法与限制

- 各编码格式都在**同一构建**对比 NV12 回读 → CPU 转 RGBA → `UpdateSubresource` 与直接使用解码表面两条路径。RIV 测试还包括复用底图、避免重复做全图转换带来的收益。
- 每种场景用 FFmpeg NVENC 生成一份 60 Hz `testsrc2` 码流，关闭 B 帧，1080p 16 Mbps、4K 40 Mbps。RIV 使用真实 `riv-hybrid` 记录，底图在计时期间修改两次；不是全屏持续变化的无损编码测试。
- 每条路径 4 轮，次序为 ABBA ABBA。每轮先预热 16 帧，计时 120 帧，共 480 帧/路径。逐帧等待 D3D11 fence，统计到离屏 RGBA 目标就绪的时间。计时不含素材生成、网络、解码器初始化、`Present`、垂直同步与桌面合成。CPU 时间来自 `GetProcessTimes`，累计进程内各线程，不是任务管理器的整机占用率。
- 断言解码和显示走的是预期路径，缺帧、意外回退、最后一帧像素误差过大、GPU 均值慢于回读都会使测试失败。另有真实 HWND 翻转交换链测试，覆盖同尺寸换编码、分辨率改变和四路并发；AV1 压测逐帧核对 4,896 个时间戳。
- 这是单机合成码流的结果，不保证其他驱动、电源模式或软件解码性能。没有据此推算真实会话 FPS、macOS / Linux 加速比例或 AV1 High 的性能。

### 复现

在具有上述系统解码器、D3D11.4、FFmpeg NVENC 的 Windows 图形会话中，关闭其他 GPU 密集任务，从仓库根目录运行：

```powershell
cargo test --locked --release --manifest-path desktop/player/Cargo.toml --lib gpu_vs_readback -- --ignored --test-threads=1 --nocapture
```

也可将过滤器换成 `h264_gpu_vs_readback`、`hevc_gpu_vs_readback`、`av1_gpu_vs_readback`、`riv_window_gpu_vs_readback` 或 `av1_low_latency_preserves_every_timestamp`。全量硬件测试把过滤器去掉并改用 `--include-ignored`。普通 `cargo test` 不调用 FFmpeg，也不会访问真实麦克风或摄像头。
