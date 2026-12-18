**Linux TUN（实验性）**：首次开启通过 pkexec 授权安装仅带 `cap_net_admin` 能力的内核副本，之后可直接开关 TUN；需要 polkit 和 setcap，取消授权会保留原服务。
