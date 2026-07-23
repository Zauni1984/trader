<?php
/**
 * Lightweight logger.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

/**
 * Stores a rolling log in an option and – when available – forwards messages
 * to the WooCommerce logger (WooCommerce ▸ Status ▸ Logs, source "spider-farmer-stock-sync").
 */
class SFSS_Logger {

	const LOG_OPTION       = 'sfss_log';
	const LAST_RESULT_KEY  = 'sfss_last_result';

	/**
	 * Write a log line.
	 *
	 * @param string $message Message text.
	 * @param string $level   One of emergency|alert|critical|error|warning|notice|info|debug.
	 * @return void
	 */
	public static function log( $message, $level = 'info' ) {
		$entry = array(
			'time'    => current_time( 'mysql' ),
			'level'   => $level,
			'message' => $message,
		);

		$log = get_option( self::LOG_OPTION, array() );
		if ( ! is_array( $log ) ) {
			$log = array();
		}
		$log[] = $entry;

		$limit = (int) SFSS_Settings::get( 'log_limit', 50 );
		if ( $limit > 0 && count( $log ) > $limit ) {
			$log = array_slice( $log, -1 * $limit );
		}
		update_option( self::LOG_OPTION, $log, false );

		if ( function_exists( 'wc_get_logger' ) ) {
			$logger = wc_get_logger();
			if ( $logger ) {
				$logger->log( $level, $message, array( 'source' => 'spider-farmer-stock-sync' ) );
			}
		}
	}

	/**
	 * Return the stored log entries (newest last).
	 *
	 * @return array<int,array<string,string>>
	 */
	public static function get_log() {
		$log = get_option( self::LOG_OPTION, array() );
		return is_array( $log ) ? $log : array();
	}

	/**
	 * Clear the stored log.
	 *
	 * @return void
	 */
	public static function clear() {
		update_option( self::LOG_OPTION, array(), false );
	}

	/**
	 * Persist the summary of the most recent run for the admin screen.
	 *
	 * @param array<string,mixed> $result Result summary.
	 * @return void
	 */
	public static function store_result( array $result ) {
		update_option( self::LAST_RESULT_KEY, $result, false );
	}

	/**
	 * Fetch the last stored run summary.
	 *
	 * @return array<string,mixed>|null
	 */
	public static function last_result() {
		$result = get_option( self::LAST_RESULT_KEY, null );
		return is_array( $result ) ? $result : null;
	}
}
