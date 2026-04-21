import os
from dataclasses import dataclass, field
from pathlib import Path
from typing import List
from dotenv import load_dotenv

load_dotenv()


def _parse_list(val: str) -> List[str]:
    return [x.strip() for x in val.split(",") if x.strip()]


@dataclass
class Config:
    market_type: str = os.getenv("MARKET_TYPE", "futures")

    api_key: str = os.getenv("API_KEY", "")
    api_secret: str = os.getenv("API_SECRET", "")

    data_api_key: str = os.getenv("DATA_API_KEY", "")
    data_api_secret: str = os.getenv("DATA_API_SECRET", "")
    exec_api_key: str = os.getenv("EXEC_API_KEY", "")
    exec_api_secret: str = os.getenv("EXEC_API_SECRET", "")

    rest_api_url: str = os.getenv("REST_API_URL", "https://fapi.binance.com")
    ws_api_url: str = os.getenv("WS_API_URL", "wss://fstream.binance.com")

    spot_rest_url: str = os.getenv("SPOT_REST_URL", "https://api.binance.com")
    spot_ws_url: str = os.getenv("SPOT_WS_URL", "wss://stream.binance.com:9443")

    capital_usdt: float = float(os.getenv("CAPITAL_USDT", 100.0))
    min_profit_threshold: float = float(os.getenv("MIN_PROFIT_THRESHOLD", 0.002))
    analysis_interval_seconds: float = float(os.getenv("ANALYSIS_INTERVAL_SECONDS", 0.1))
    triangular_interval_seconds: float = float(os.getenv("TRIANGULAR_INTERVAL_SECONDS", 0.1))
    top_symbols_to_analyze: int = int(os.getenv("TOP_SYMBOLS_TO_ANALYZE", 40))
    combination_size: int = int(os.getenv("COMBINATION_SIZE", 5))
    global_pool: bool = os.getenv("GLOBAL_POOL", "true").lower() == "true"
    leverage: int = int(os.getenv("LEVERAGE", 10))
    max_daily_loss_percent: float = float(os.getenv("MAX_DAILY_LOSS_PERCENT", 10.0))
    live_trading: bool = os.getenv("LIVE_TRADING", "false").lower() == "true"
    qaoa_layers: int = int(os.getenv("QAOA_LAYERS", 4))
    qaoa_shots: int = int(os.getenv("QAOA_SHOTS", 4096))
    data_file: Path = Path(os.getenv("DATA_FILE", "data/trades.json"))

    use_gpu: bool = os.getenv("USE_GPU", "false").lower() == "true"
    gpu_device_id: int = int(os.getenv("GPU_DEVICE_ID", 0))
    cuquantum_enabled: bool = os.getenv("CUQUANTUM_ENABLED", "true").lower() == "true"
    aer_simulation_method: str = os.getenv("AER_SIMULATION_METHOD", "statevector")

    use_ws_orders: bool = os.getenv("USE_WS_ORDERS", "true").lower() == "true"

    alert_webhook_url: str = os.getenv("ALERT_WEBHOOK_URL", "")
    alert_telegram_token: str = os.getenv("ALERT_TELEGRAM_TOKEN", "")
    alert_telegram_chat_id: str = os.getenv("ALERT_TELEGRAM_CHAT_ID", "")
    alert_min_interval: int = int(os.getenv("ALERT_MIN_INTERVAL", 60))

    order_confirmation_timeout: float = float(os.getenv("ORDER_CONFIRMATION_TIMEOUT", 5.0))
    max_order_retries: int = int(os.getenv("MAX_ORDER_RETRIES", 3))
    circuit_breaker_threshold: int = int(os.getenv("CIRCUIT_BREAKER_THRESHOLD", 5))
    circuit_breaker_reset_time: int = int(os.getenv("CIRCUIT_BREAKER_RESET_TIME", 60))

    open_path_enabled: bool = os.getenv("OPEN_PATH_ENABLED", "false").lower() == "true"
    target_assets: List[str] = field(default_factory=lambda: _parse_list(os.getenv("TARGET_ASSETS", "BTC,ETH,SOL,BNB")))
    accumulation_mode: str = os.getenv("ACCUMULATION_MODE", "hold")
    spot_order_type: str = os.getenv("SPOT_ORDER_TYPE", "IOC")
    spot_ws_streams_per_conn: int = int(os.getenv("SPOT_WS_STREAMS_PER_CONN", 350))
    gpu_top_symbols: int = int(os.getenv("GPU_TOP_SYMBOLS", 100))

    margin_enabled: bool = os.getenv("MARGIN_ENABLED", "false").lower() == "true"
    margin_leverage: int = int(os.getenv("MARGIN_LEVERAGE", 5))

    @property
    def effective_top_symbols(self) -> int:
        return self.gpu_top_symbols if self.use_gpu else self.top_symbols_to_analyze

    @property
    def is_spot(self) -> bool:
        return self.market_type.lower() == "spot"

    @property
    def effective_rest_url(self) -> str:
        return self.spot_rest_url if self.is_spot else self.rest_api_url

    @property
    def effective_ws_url(self) -> str:
        return self.spot_ws_url if self.is_spot else self.ws_api_url

    @property
    def effective_leverage(self) -> int:
        if self.is_spot:
            return self.margin_leverage if self.margin_enabled else 1
        return self.leverage

    def get_data_keys(self):
        k = self.data_api_key or self.api_key
        s = self.data_api_secret or self.api_secret
        return k, s

    def get_exec_keys(self):
        k = self.exec_api_key or self.api_key
        s = self.exec_api_secret or self.api_secret
        return k, s

    def validate(self):
        has_main = self.api_key and self.api_secret
        has_dual = (self.data_api_key and self.data_api_secret and
                    self.exec_api_key and self.exec_api_secret)
        if not has_main and not has_dual:
            raise ValueError("Clés API manquantes (API_KEY ou DATA_API_KEY+EXEC_API_KEY)")
        if self.capital_usdt <= 0:
            raise ValueError("Capital invalide")
        if self.top_symbols_to_analyze < self.combination_size:
            raise ValueError("Configuration de boucles invalide")
        if self.is_spot and self.open_path_enabled:
            if not self.target_assets:
                raise ValueError("TARGET_ASSETS requis en mode open_path")
            if self.combination_size > 5:
                raise ValueError("COMBINATION_SIZE max 5 en mode spot open_path (friction)")
        self.data_file.parent.mkdir(parents=True, exist_ok=True)
        return self


def load_config() -> Config:
    return Config().validate()
