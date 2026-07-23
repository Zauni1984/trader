<?php
/**
 * Fetches and parses the Spider Farmer stock CSV.
 *
 * @package SpiderFarmerStockSync
 */

defined( 'ABSPATH' ) || exit;

/**
 * Downloads the configured CSV and turns the messy multi-region layout into a
 * clean array of SKU => quantity for the selected region column.
 */
class SFSS_Fetcher {

	/**
	 * Header labels that must never be treated as a product row.
	 *
	 * @var string[]
	 */
	private static $header_labels = array( 'sku', 'model name', 'total inventory', 'sales remarks' );

	/**
	 * Fetch and parse the stock list.
	 *
	 * @param string   $url          CSV source URL.
	 * @param int      $sku_index    Zero-based SKU column index.
	 * @param int      $stock_index  Zero-based stock column index.
	 * @return array{records:array<string,int>,rows:int,raw_count:int}|WP_Error
	 */
	public static function fetch( $url, $sku_index, $stock_index ) {
		$url = self::normalize_url( $url );

		if ( empty( $url ) ) {
			return new WP_Error( 'sfss_no_url', __( 'Es ist keine CSV-Quelle konfiguriert.', 'spider-farmer-stock-sync' ) );
		}

		$response = wp_remote_get(
			$url,
			array(
				'timeout'     => 30,
				'redirection' => 5,
				'user-agent'  => 'SpiderFarmerStockSync/' . SFSS_VERSION . '; ' . home_url(),
				'headers'     => array( 'Accept' => 'text/csv,*/*' ),
			)
		);

		if ( is_wp_error( $response ) ) {
			return $response;
		}

		$code = (int) wp_remote_retrieve_response_code( $response );
		if ( $code < 200 || $code >= 300 ) {
			return new WP_Error(
				'sfss_http_error',
				sprintf(
					/* translators: %d: HTTP status code. */
					__( 'Der Abruf der CSV-Datei schlug fehl (HTTP-Status %d). Prüfe die Freigabe/den Link.', 'spider-farmer-stock-sync' ),
					$code
				)
			);
		}

		$body = wp_remote_retrieve_body( $response );
		if ( '' === trim( (string) $body ) ) {
			return new WP_Error( 'sfss_empty', __( 'Die abgerufene CSV-Datei war leer.', 'spider-farmer-stock-sync' ) );
		}

		// A login/permission problem returns HTML, not CSV.
		$sniff = ltrim( $body );
		if ( 0 === stripos( $sniff, '<!doctype html' ) || 0 === stripos( $sniff, '<html' ) ) {
			return new WP_Error(
				'sfss_not_csv',
				__( 'Die Quelle lieferte HTML statt CSV zurück. Das Google-Sheet ist vermutlich nicht öffentlich freigegeben bzw. veröffentlicht.', 'spider-farmer-stock-sync' )
			);
		}

		return self::parse( $body, $sku_index, $stock_index );
	}

	/**
	 * Parse a CSV string into a clean SKU => quantity map.
	 *
	 * The parser tolerates the header/remarks block at the top of the sheet,
	 * empty spacer columns and non-numeric cells; only rows whose SKU cell is
	 * a plausible SKU and whose stock cell is a non-negative integer are kept.
	 *
	 * @param string $csv          Raw CSV text.
	 * @param int    $sku_index    Zero-based SKU column index.
	 * @param int    $stock_index  Zero-based stock column index.
	 * @return array{records:array<string,int>,rows:int,raw_count:int}
	 */
	public static function parse( $csv, $sku_index, $stock_index ) {
		$records   = array();
		$raw_count = 0;

		// Normalise line endings and use a stream so fgetcsv correctly handles
		// quoted fields that contain embedded newlines (the remarks block).
		$csv    = str_replace( array( "\r\n", "\r" ), "\n", (string) $csv );
		$handle = fopen( 'php://temp', 'r+' );
		if ( false === $handle ) {
			return array(
				'records'   => array(),
				'rows'      => 0,
				'raw_count' => 0,
			);
		}
		fwrite( $handle, $csv );
		rewind( $handle );

		while ( false !== ( $row = fgetcsv( $handle, 0, ',', '"', '\\' ) ) ) {
			if ( ! is_array( $row ) ) {
				continue;
			}
			++$raw_count;

			$sku = isset( $row[ $sku_index ] ) ? trim( (string) $row[ $sku_index ] ) : '';
			if ( '' === $sku ) {
				continue;
			}

			// Skip obvious header/label rows.
			if ( in_array( strtolower( $sku ), self::$header_labels, true ) ) {
				continue;
			}

			if ( ! isset( $row[ $stock_index ] ) ) {
				continue;
			}

			$stock_raw = trim( (string) $row[ $stock_index ] );

			// Only accept clean non-negative integers (e.g. "no stock" or an
			// empty cell means "no EU data" and is skipped).
			if ( '' === $stock_raw || ! preg_match( '/^\d+$/', $stock_raw ) ) {
				continue;
			}

			// Last occurrence wins if a SKU appears twice.
			$records[ $sku ] = (int) $stock_raw;
		}

		fclose( $handle );

		return array(
			'records'   => $records,
			'rows'      => count( $records ),
			'raw_count' => $raw_count,
		);
	}

	/**
	 * Turn a normal Google Sheets URL into a CSV export URL.
	 *
	 * A "Publish to web" CSV link or any URL that already looks like CSV is
	 * returned unchanged; a standard edit/view URL is converted to the gviz
	 * CSV export endpoint, preserving the selected tab (gid).
	 *
	 * @param string $url Source URL.
	 * @return string
	 */
	public static function normalize_url( $url ) {
		$url = trim( (string) $url );
		if ( '' === $url ) {
			return '';
		}

		// Already a CSV export / published CSV link – leave it alone.
		if ( false !== stripos( $url, 'output=csv' ) || false !== stripos( $url, 'tqx=out:csv' ) || false !== stripos( $url, '/pub?' ) ) {
			return $url;
		}

		// Extract the spreadsheet ID.
		if ( ! preg_match( '#/spreadsheets/d/([a-zA-Z0-9_-]+)#', $url, $m ) ) {
			return $url;
		}
		$sheet_id = $m[1];

		// Extract the gid (tab) from the fragment or the query.
		$gid = '0';
		if ( preg_match( '/[#&?]gid=(\d+)/', $url, $g ) ) {
			$gid = $g[1];
		}

		return sprintf(
			'https://docs.google.com/spreadsheets/d/%s/gviz/tq?tqx=out:csv&gid=%s',
			rawurlencode( $sheet_id ),
			rawurlencode( $gid )
		);
	}
}
